//! Word and Excel files that people marked, filled in.
//!
//! Opening a template does all that does not depend on data: it finds the marks, puts texts together that a program tore apart, checks the
//! file, and turns each part that changes into a list of steps over its own bytes. Filling it in goes through these lists once. Parts
//! without a mark are copied as they are packed.

mod data;
mod mark;
mod marks;
mod rows;
mod sheet;
mod word;

use std::collections::{BTreeSet, HashMap, HashSet};
use std::io::{Cursor, Write};

use flate2::{Compress, Compression};

pub use data::{Data, List, Record};
pub use mark::Words;
pub use marks::{Asked, Fault, Field, Fields, Part, Place, Problem, Sort};

use crate::book::{self, Styles};
use crate::error::{Error, Limit};
use crate::kind::{self, Kind};
use crate::package::{self, Relations, TYPES, relations_of};
use crate::picture::{Look, Size, blip};
use crate::scan::Scan;
use crate::tree::{Tree, one_way};
use crate::xml::{Tag, narrow};
use crate::zip::{self, Directory, Packed, Stream, key};
use data::{Found, Scope};
use mark::Act;
use marks::Marks;
use sheet::{Book, Follows, Ground, Moved, Raw};
use word::{Bad, Page};

/// Bytes gathered before they are packed.
const FULL: usize = 64 << 10;
const RELATIONS: &str = "http://schemas.openxmlformats.org/officeDocument/2006/relationships";
const HEAD: &str = "<?xml version=\"1.0\" encoding=\"UTF-8\" standalone=\"yes\"?>\n";

/// How a template is read, and how far filling it in may go.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct TemplateOptions {
    /// Words of the marks in another language.
    pub words: Words,
    /// Bytes all its parts may have unpacked.
    pub unpacked: u64,
    /// How often sections may be repeated in one filling, all together.
    pub repeats: u64,
    /// Bytes one filling may write before they are packed.
    pub output: u64,
}

impl Default for TemplateOptions {
    fn default() -> Self {
        Self {
            words: Words::default(),
            unpacked: 256 << 20,
            repeats: 1_000_000,
            output: 1 << 30,
        }
    }
}

#[derive(Clone, Debug)]
enum Held {
    /// As it is packed.
    Same(Packed),
    Page(usize),
    Sheet(usize),
    Follower(usize),
    Shapes(usize),
    /// The drawing of a sheet that gets pictures.
    Drawing,
}

/// A Word or Excel file with marks, ready to be filled in as often as needed, from several threads at once.
#[derive(Clone, Debug)]
pub struct Template {
    kind: Kind,
    options: TemplateOptions,
    marks: Marks,
    /// The parts of the file in their order.
    parts: Vec<(String, Held)>,
    pages: Vec<Page>,
    book: Book,
    /// What parts say of others, for those that may get pictures.
    relations: HashMap<String, Vec<u8>>,
    /// Drawings that are there already, for sheets that get pictures: as they are if no rows move.
    drawings: HashMap<String, Vec<u8>>,
    types: Vec<u8>,
    /// What the names of new parts begin with: no part is called that yet.
    tag: String,
}

struct Files<'f> {
    scan: Scan<Cursor<&'f [u8]>>,
    directory: Directory,
    most: u64,
    /// Parts that were taken, with what became of them.
    taken: HashMap<String, Option<Held>>,
}

impl Files<'_> {
    fn has(&self, part: &str) -> bool {
        self.directory.find(part).is_some()
    }

    /// A part of XML, in UTF-8.
    fn read(&mut self, part: &str) -> Result<Vec<u8>, Error> {
        let entry = self.directory.find(part);
        let entry = entry.ok_or_else(|| Error::damaged(part))?;
        self.scan.stream.whole(entry, self.most).map(narrow)
    }

    fn relations(&mut self, part: &str) -> Result<Relations, Error> {
        package::relations(&mut self.scan, &self.directory, part)
    }

    fn becomes(&mut self, part: &str, held: Held) {
        self.taken.insert(key(part), Some(held));
    }

    /// Takes elements out of a part.
    fn without(&mut self, part: &str, is: &dyn Fn(Tag<'_>) -> bool) -> Result<(), Error> {
        let bytes = without(self.read(part)?, part, is)?;
        self.put(part, &bytes)
    }

    fn put(&mut self, part: &str, bytes: &[u8]) -> Result<(), Error> {
        let packed = pack(bytes)?;
        self.becomes(part, Held::Same(packed));
        Ok(())
    }
}

fn pack(bytes: &[u8]) -> Result<Packed, Error> {
    zip::pack(&mut Compress::new(Compression::new(6), false), bytes)
}

impl Template {
    /// Reads a `.docx`, `.dotx`, `.xlsx` or `.xltx`. What is wrong with its marks is no error: see [`Template::problems`].
    pub fn open(file: &[u8], options: &TemplateOptions) -> Result<Self, Error> {
        let kind = kind::of(&mut Cursor::new(file))?;
        #[allow(
            clippy::wildcard_enum_match_arm,
            reason = "only four kinds are templates"
        )]
        let word = match kind {
            Kind::Docx | Kind::Dotx => true,
            Kind::Xlsx | Kind::Xltx => false,
            other => return Err(Error::WrongKind(other)),
        };
        let mut cursor = Cursor::new(file);
        let directory = Directory::read(&mut cursor, 10_000)?;
        let scan = Scan::new(Stream::new(cursor, options.unpacked), 1 << 20);
        let mut files = Files {
            scan,
            directory,
            most: options.unpacked,
            taken: HashMap::new(),
        };
        let main = package::main_part(&mut files.scan, &files.directory)?;
        let main = main.ok_or_else(|| Error::damaged(""))?;
        let mut template = Self {
            kind: if word { Kind::Docx } else { Kind::Xlsx },
            options: options.clone(),
            marks: Marks::new(options),
            parts: Vec::new(),
            pages: Vec::new(),
            book: Book::default(),
            relations: HashMap::new(),
            drawings: HashMap::new(),
            types: Vec::new(),
            tag: package::unused(&files.directory, "filled"),
        };
        template.links(&mut files)?;
        template.types = files.read(TYPES)?;
        files.taken.insert(key(TYPES), None);
        if word {
            template.word(&mut files, &main)?;
        } else {
            template.excel(&mut files, &main)?;
        }
        template.marks.in_order();
        template.types = plain_kind(std::mem::take(&mut template.types));
        for entry in files.directory.entries.clone() {
            if entry.name.ends_with('/') {
                continue;
            }
            let held = match files.taken.remove(&key(&entry.name)) {
                Some(None) => continue,
                Some(Some(held)) => held,
                None => {
                    // Unpacked once to see that it is whole, and to count what it has.
                    files.scan.stream.whole(&entry, files.most)?;
                    Held::Same(Packed {
                        stored: entry.stored,
                        crc: entry.crc,
                        size: u32::try_from(entry.size)
                            .map_err(|_| Error::TooLarge(Limit::Unpacked))?,
                        bytes: files.scan.stream.packed(&entry)?,
                    })
                }
            };
            template.parts.push((entry.name, held));
        }
        // A program that looks at the beginning of a file finds there what an Office file begins with.
        template
            .parts
            .sort_by_key(|(name, _)| name != "_rels/.rels");
        Ok(template)
    }

    /// `Docx` or `Xlsx`: what the filled file is.
    pub fn kind(&self) -> Kind {
        self.kind
    }

    /// All that is wrong with its marks. It can be filled in only if there is nothing.
    pub fn problems(&self) -> &[Problem] {
        &self.marks.problems
    }

    /// The fields its marks ask for, each once, in the order they first stand there.
    pub fn fields(&self) -> Vec<Asked> {
        self.marks.asked()
    }

    /// The marks that do not fit these fields.
    pub fn check(&self, fields: &Fields) -> Vec<Problem> {
        self.marks.check(fields)
    }

    /// About how many bytes it takes in memory.
    pub fn size(&self) -> usize {
        let packed: usize = self
            .parts
            .iter()
            .map(|(name, held)| match held {
                Held::Same(packed) => name.len() + packed.bytes.len(),
                Held::Page(_)
                | Held::Sheet(_)
                | Held::Follower(_)
                | Held::Shapes(_)
                | Held::Drawing => name.len(),
            })
            .sum();
        let other: usize = self
            .relations
            .values()
            .chain(self.drawings.values())
            .map(Vec::len)
            .sum();
        packed
            + other
            + self.types.len()
            + self.marks.all.len() * 200
            + self.pages.iter().map(Page::size).sum::<usize>()
            + self
                .book
                .sheets
                .iter()
                .map(sheet::Sheet::size)
                .sum::<usize>()
    }

    /// Fills it in and writes the file, from its beginning to its end.
    pub fn fill<W: Write>(&self, data: &Record<'_>, out: W) -> Result<W, Error> {
        if let Some(problem) = self.marks.problems.first() {
            return Err(Error::BadTemplate(Box::new(problem.clone())));
        }
        let mut render = Render {
            marks: &self.marks,
            tag: self.tag.clone(),
            out: Vec::with_capacity(FULL * 2),
            drawings: 0,
            media: Media::default(),
            here: BTreeSet::new(),
            held: 0,
            repeats: self.options.repeats,
            left: self.options.output,
        };
        let scope = Scope::new(data);
        let mut zip = zip::Writer::new(out, 3);
        let laid = render.laid(&self.book, &scope)?;
        let moved = Moved::new(&self.book, &laid);
        let mut relations: Vec<(String, Vec<Link>)> = Vec::new();
        let mut types: Vec<String> = Vec::new();
        for (name, held) in &self.parts {
            match held {
                Held::Same(packed) => {
                    render.wrote(packed.size as usize)?;
                    zip.packed(name, packed)?;
                }
                Held::Page(n) => {
                    if let Some(page) = self.pages.get(*n) {
                        render.page(&mut zip, name, page, &scope)?;
                        relations.push((name.clone(), render.links()));
                    }
                }
                Held::Sheet(n) => {
                    let anchors = render.sheet(&mut zip, &moved, *n, &scope)?;
                    let links = render.links();
                    let drawing = self.book.sheets.get(*n).and_then(|s| s.drawing.as_ref());
                    let Some((part, there)) = drawing.filter(|_| !anchors.is_empty()) else {
                        relations.push((name.clone(), Vec::new()));
                        continue;
                    };
                    let (part, before) = if *there {
                        (part.clone(), self.drawing(part, &moved))
                    } else {
                        let part = format!("xl/drawings/{}-{n}.xml", self.tag);
                        types.push(format!(
                            "<Override PartName=\"/{part}\" ContentType=\"application/vnd.openxmlformats-officedocument.drawing+xml\"/>"
                        ));
                        let link = Link {
                            id: self.tag.clone(),
                            kind: "drawing",
                            target: format!("/{part}"),
                        };
                        relations.push((name.clone(), vec![link]));
                        (part, None)
                    };
                    let bytes = sheet::draw(before, &anchors);
                    render.wrote(bytes.len())?;
                    zip.part(&part, &bytes)?;
                    relations.push((part, links));
                    if *there {
                        relations.push((name.clone(), Vec::new()));
                    }
                }
                Held::Drawing => {}
                Held::Follower(n) => {
                    if let Some(follower) = self.book.followers.get(*n) {
                        let bytes = moved.follower(follower);
                        render.wrote(bytes.len())?;
                        zip.part(name, &bytes)?;
                    }
                }
                Held::Shapes(n) => {
                    if let Some(shapes) = self.book.shapes.get(*n) {
                        zip.part(name, moved.shapes(shapes).as_bytes())?;
                    }
                }
            }
        }
        // Drawings that were to get a picture and got none.
        let written: HashSet<String> = relations.iter().map(|(part, _)| key(part)).collect();
        for (name, held) in &self.parts {
            if let Held::Drawing = held
                && !written.contains(&key(name))
            {
                let bytes = self.drawing(name, &moved).unwrap_or_default();
                zip.part(name, &bytes)?;
                relations.push((name.clone(), Vec::new()));
            }
        }
        if moved.too_long() {
            return Err(Error::TooLarge(Limit::Output));
        }
        for media in &render.media.all {
            zip.part(&media.part(self.folder()), media.bytes)?;
        }
        for (part, links) in &relations {
            let before = self.relations.get(&key(part)).map(Vec::as_slice);
            if before.is_none() && links.is_empty() {
                continue;
            }
            let links: Vec<String> = links.iter().map(|l| l.written(self.folder())).collect();
            let bytes = package::add(before, &links, || {
                format!(
                    "{HEAD}<Relationships xmlns=\"http://schemas.openxmlformats.org/package/2006/relationships\"></Relationships>"
                )
            });
            zip.part(&relations_of(part), &bytes)?;
        }
        for media in &render.media.all {
            let end = media.look.format.extension();
            let line = format!("<Default Extension=\"{end}\" ContentType=\"image/{end}\"/>");
            if !types.contains(&line) && !package::knows(&self.types, end) {
                types.push(line);
            }
        }
        if !package::knows(&self.types, "rels") {
            types.push(package::RELATIONS.to_owned());
        }
        zip.part(TYPES, &package::add(Some(&self.types), &types, String::new))?;
        zip.finish()
    }

    /// The drawing of a sheet as it is before pictures are put into it.
    fn drawing(&self, part: &str, moved: &sheet::Moved<'_>) -> Option<Vec<u8>> {
        let follower = self.book.follower(part);
        match follower {
            Some(follower) if self.book.moves() => Some(moved.follower(follower)),
            _ => self.drawings.get(&key(part)).cloned(),
        }
    }

    fn folder(&self) -> &'static str {
        if self.kind == Kind::Docx {
            "word"
        } else {
            "xl"
        }
    }

    /// Refuses files that bring in others, and takes a document off the template it was once made from.
    fn links(&mut self, files: &mut Files<'_>) -> Result<(), Error> {
        let parts: Vec<String> = files
            .directory
            .entries
            .iter()
            .filter_map(|e| {
                let (folder, name) = e.name.rsplit_once('/')?;
                let folder = folder.strip_suffix("_rels")?;
                Some(format!("{folder}{}", name.strip_suffix(".rels")?))
            })
            .collect();
        for part in parts {
            let mut attached = HashSet::new();
            for relation in files.relations(&part)?.all {
                let refused = match relation.kind.as_str() {
                    "attachedTemplate" => {
                        attached.insert(relation.id);
                        false
                    }
                    "hyperlink" => false,
                    // The numbers behind a chart are kept in a workbook of its own.
                    "package" => relation.outside || !part.contains("charts/"),
                    "oleObject" | "control" | "aFChunk" | "subDocument" | "externalLink"
                    | "externalLinkPath" | "connections" | "queryTable" | "frame"
                    | "vbaProject" | "xlMacrosheet" => true,
                    _ => relation.outside,
                };
                if refused {
                    return Err(Error::Refused { part });
                }
            }
            if !attached.is_empty() {
                files.without(&part, &|t| t.local() == b"attachedTemplate")?;
                files.without(&relations_of(&part), &|t| {
                    t.local() == b"Relationship"
                        && t.text(b"Id").is_some_and(|id| attached.contains(&id))
                })?;
            }
        }
        Ok(())
    }

    fn word(&mut self, files: &mut Files<'_>, main: &str) -> Result<(), Error> {
        let mut parts = vec![(main.to_owned(), Part::Document)];
        let mut known = HashSet::from([key(main)]);
        for relation in files.relations(main)?.all {
            let part = match relation.kind.as_str() {
                "header" => Part::Header,
                "footer" => Part::Footer,
                "footnotes" => Part::Footnotes,
                "endnotes" => Part::Endnotes,
                _ => continue,
            };
            if known.insert(key(&relation.target)) {
                parts.push((relation.target, part));
            }
        }
        let mut width = None;
        for (name, part) in parts {
            let bytes = files.read(&name)?;
            let before = (self.marks.all.len(), self.marks.problems.len());
            let page = word::compile(bytes, part, &mut self.marks, &mut width);
            let page = page.map_err(|bad| match bad {
                Bad::Broken => Error::damaged(&name),
                Bad::Linked => Error::Refused { part: name.clone() },
            })?;
            if (self.marks.all.len(), self.marks.problems.len()) == before {
                continue;
            }
            files.becomes(&name, Held::Page(self.pages.len()));
            self.pages.push(page);
            self.keep_relations(files, &name)?;
        }
        Ok(())
    }

    /// Takes out what a part says of others, as it may have to say more.
    fn keep_relations(&mut self, files: &mut Files<'_>, part: &str) -> Result<(), Error> {
        let name = relations_of(part);
        if files.has(&name) {
            self.relations.insert(key(part), files.read(&name)?);
            files.taken.insert(key(&name), None);
        }
        Ok(())
    }

    fn excel(&mut self, files: &mut Files<'_>, main: &str) -> Result<(), Error> {
        let workbook = Tree::own(files.read(main)?);
        let mut workbook = workbook.ok_or_else(|| Error::damaged(main))?;
        let relations = files.relations(main)?;
        let of = |kind: &str| relations.first(kind).map(str::to_owned);
        let texts = match of("sharedStrings").filter(|p| files.has(p)) {
            Some(part) => {
                let bytes = files.read(&part)?;
                sheet::texts(bytes).ok_or_else(|| Error::damaged(&part))?
            }
            None => HashMap::new(),
        };
        let (names, from_1904) = book::names(&workbook).ok_or_else(|| Error::damaged(main))?;
        let mut drafts = Vec::new();
        let mut follows: Vec<(String, Follows, Option<usize>)> = Vec::new();
        let mut old = Vec::new();
        let mut parts = HashSet::new();
        for (name, id) in names {
            let Some(relation) = relations.get(&id) else {
                return Err(Error::damaged(main));
            };
            let part = relation.target.clone();
            let mut drawing = None;
            let mut tables = Vec::new();
            for line in files.relations(&part)?.all {
                let sheet = Some(drafts.len());
                let kind = match line.kind.as_str() {
                    "table" => {
                        tables.push(tree_of(files.read(&line.target)?, &line.target)?);
                        Follows::Table
                    }
                    "comments" | "threadedComment" => Follows::Comments,
                    "vmlDrawing" => {
                        old.push((line.target, drafts.len()));
                        continue;
                    }
                    "drawing" => {
                        for chart in files.relations(&line.target)?.all {
                            if chart.kind == "chart" {
                                follows.push((chart.target, Follows::Chart, None));
                            }
                        }
                        drawing = Some(line.target.clone());
                        Follows::Drawing
                    }
                    _ => continue,
                };
                follows.push((line.target, kind, sheet));
            }
            if relation.kind != "worksheet" {
                // A sheet that is a chart: only its numbers follow.
                follows
                    .retain(|(p, kind, _)| *kind == Follows::Chart || drawing.as_ref() != Some(p));
                continue;
            }
            // Two sheets of one part could not be filled in each by itself.
            if !parts.insert(key(&part)) {
                return Err(Error::damaged(main));
            }
            let bytes = one_way(files.read(&part)?).ok_or_else(|| Error::damaged(&part))?;
            let raw = Raw {
                bytes,
                part,
                name,
                tables,
                drawing,
            };
            let draft = sheet::draft(raw, &texts, &mut self.marks);
            drafts.push(draft.map_err(|p| self.broken(&p))?);
        }
        for relation in &relations.all {
            if relation.kind == "pivotCacheDefinition" {
                follows.push((relation.target.clone(), Follows::Pivot, None));
            }
        }
        let names: Vec<String> = drafts.iter().map(|d| d.name().to_owned()).collect();
        let grounds: Vec<Ground> = drafts.iter_mut().map(sheet::Draft::ground).collect();
        self.book = Book::new(&names, grounds, from_1904);
        let moves = self.book.moves();
        let part = of("styles").unwrap_or_default();
        let styles = if files.has(&part) {
            files.read(&part)?
        } else {
            b"<styleSheet><cellXfs/></styleSheet>".to_vec()
        };
        let mut styles = Styles::new(styles).ok_or_else(|| Error::damaged(&part))?;
        for draft in drafts {
            let changes = moves || draft.changes();
            let before = self.marks.all.len();
            let sheet = draft.finish(&self.book, &mut styles, &mut self.marks);
            let sheet = sheet.map_err(|p| self.broken(&p))?;
            if changes || self.marks.all.len() > before {
                files.becomes(&sheet.part, Held::Sheet(self.book.sheets.len()));
            }
            if let Some((drawing, there)) = &sheet.drawing
                && sheet.pictured
            {
                let (sheet, drawing, there) = (sheet.part.clone(), drawing.clone(), *there);
                self.keep_relations(files, &sheet)?;
                if there {
                    if self.drawings.contains_key(&key(&drawing)) {
                        return Err(Error::damaged(&drawing));
                    }
                    self.keep_relations(files, &drawing)?;
                    self.drawings.insert(key(&drawing), files.read(&drawing)?);
                    files.becomes(&drawing, Held::Drawing);
                }
            }
            self.book.sheets.push(sheet);
        }
        if styles.changed() {
            files.put(&part, &styles.written())?;
        }
        book::reckon(&mut workbook);
        let chain = of("calcChain");
        if let Some(chain) = &chain {
            files.without(&relations_of(main), &|t| {
                t.text(b"Type").is_some_and(|k| k.ends_with("/calcChain"))
            })?;
            files.taken.insert(key(chain), None);
            self.types = without(std::mem::take(&mut self.types), TYPES, &|t| {
                t.text(b"PartName").is_some_and(|p| key(&p) == key(chain))
            })?;
        }
        let workbook = workbook.written();
        if !moves {
            return files.put(main, &workbook);
        }
        let broken = |part: &str| Error::damaged(part);
        files.becomes(main, Held::Follower(self.book.followers.len()));
        let done = self.book.follow(main, Follows::Workbook, None, workbook);
        done.ok_or_else(|| broken(main))?;
        for (part, kind, sheet) in follows {
            if self.book.follower(&part).is_some() {
                continue;
            }
            if !matches!(files.taken.get(&key(&part)), Some(Some(Held::Drawing))) {
                files.becomes(&part, Held::Follower(self.book.followers.len()));
            }
            let bytes = files.read(&part)?;
            let done = self.book.follow(&part, kind, sheet, bytes);
            done.ok_or_else(|| broken(&part))?;
        }
        for (part, sheet) in old {
            files.becomes(&part, Held::Shapes(self.book.shapes.len()));
            let bytes = files.read(&part)?;
            let done = self.book.shapes(sheet, bytes);
            done.ok_or_else(|| broken(&part))?;
        }
        Ok(())
    }
}

impl Template {
    /// What to say of a part that could not be taken in.
    fn broken(&self, part: &str) -> Error {
        if self.marks.full {
            Error::TooLarge(Limit::Unpacked)
        } else {
            Error::damaged(part)
        }
    }
}

fn without(bytes: Vec<u8>, part: &str, is: &dyn Fn(Tag<'_>) -> bool) -> Result<Vec<u8>, Error> {
    let mut tree = tree_of(bytes, part)?;
    for id in tree.all(0) {
        if is(tree.tag(id)) {
            tree.remove(id);
        }
    }
    Ok(tree.written())
}

pub(crate) fn tree_of(bytes: Vec<u8>, part: &str) -> Result<Tree, Error> {
    Tree::parse(bytes).ok_or_else(|| Error::damaged(part))
}

/// A file made from a `.dotx` or `.xltx` is a document or a workbook.
fn plain_kind(types: Vec<u8>) -> Vec<u8> {
    let text = String::from_utf8_lossy(&types);
    text.replace(
        "wordprocessingml.template.main",
        "wordprocessingml.document.main",
    )
    .replace("spreadsheetml.template.main", "spreadsheetml.sheet.main")
    .into_bytes()
}

/// What a filled part says of another.
struct Link {
    id: String,
    kind: &'static str,
    /// The part, or for a picture its name without the folder.
    target: String,
}

impl Link {
    fn written(&self, folder: &str) -> String {
        let Self { id, kind, target } = self;
        let target = if target.starts_with('/') {
            target.clone()
        } else {
            format!("/{folder}/media/{target}")
        };
        format!("<Relationship Id=\"{id}\" Type=\"{RELATIONS}/{kind}\" Target=\"{target}\"/>")
    }
}

/// The pictures the filled file has.
#[derive(Default)]
struct Media<'d> {
    all: Vec<Medium<'d>>,
    /// Their numbers by where their bytes are in memory, and by what is in them.
    places: HashMap<(usize, usize), usize>,
    sums: HashMap<(u32, usize), Vec<usize>>,
}

/// A picture the filled file has, once however often it is shown.
struct Medium<'d> {
    bytes: &'d [u8],
    look: Look,
    name: String,
}

impl Medium<'_> {
    fn part(&self, folder: &str) -> String {
        format!(
            "{folder}/media/{}.{}",
            self.name,
            self.look.format.extension()
        )
    }
}

/// One filling.
struct Render<'d> {
    marks: &'d Marks,
    tag: String,
    out: Vec<u8>,
    drawings: u32,
    media: Media<'d>,
    /// Pictures the part being written shows.
    here: BTreeSet<usize>,
    /// Bytes gathered for the cell being written.
    held: usize,
    repeats: u64,
    left: u64,
}

impl<'d> Render<'d> {
    fn find(&self, mark: u32, scope: &Scope<'_, 'd>) -> Found<'d> {
        self.marks.get(mark).map_or(Found::Nothing, |m| {
            scope.find(&m.path, &self.marks.words.number)
        })
    }

    fn bad(&self, mark: u32, scope: &Scope<'_, '_>) -> Error {
        Error::BadData {
            mark: self.marks.shown(mark),
            rows: scope.rows(),
        }
    }

    /// How often a section stands there, and the list it goes through.
    fn times(
        &self,
        mark: u32,
        scope: &Scope<'_, 'd>,
    ) -> Result<(usize, Option<&'d List<'d>>), Error> {
        let found = self.find(mark, scope);
        let there = match (self.marks.get(mark).and_then(|m| m.is.as_deref()), found) {
            (Some(is), Found::Data(Data::Text(text) | Data::Value(text, _))) => text.trim() == is,
            (Some(is), Found::Nothing | Found::Data(Data::None)) => is.is_empty(),
            (Some(_), _) => return Err(self.bad(mark, scope)),
            (None, Found::Nothing) => false,
            (None, Found::Data(data)) => data.is_there(),
            (None, Found::Value(value)) => Data::Value("".into(), *value).is_there(),
        };
        match (self.marks.act(mark), found) {
            (Some(Act::Each), Found::Data(Data::List(list))) => Ok((list.len(), Some(list))),
            (Some(Act::Each), Found::Nothing | Found::Data(Data::None)) => Ok((0, None)),
            (Some(Act::Each), _) => Err(self.bad(mark, scope)),
            (Some(Act::Unless), _) => Ok((usize::from(!there), None)),
            _ => Ok((usize::from(there), None)),
        }
    }

    fn repeat(&mut self) -> Result<(), Error> {
        self.repeats = self
            .repeats
            .checked_sub(1)
            .ok_or(Error::TooLarge(Limit::Repeats))?;
        Ok(())
    }

    fn wrote(&mut self, bytes: usize) -> Result<(), Error> {
        self.left = self
            .left
            .checked_sub(bytes as u64)
            .ok_or(Error::TooLarge(Limit::Output))?;
        Ok(())
    }

    /// The number of the relation to a picture, and how large it is shown; None where there is none.
    fn picture(
        &mut self,
        mark: u32,
        scope: &Scope<'_, 'd>,
        room: Size,
    ) -> Result<Option<(String, u32, u32)>, Error> {
        let bytes: &'d [u8] = match self.find(mark, scope) {
            Found::Nothing => return Ok(None),
            Found::Data(Data::Picture(bytes)) => bytes,
            // An empty text holds as little as nothing does.
            Found::Data(data) if !data.is_there() => return Ok(None),
            Found::Data(_) | Found::Value(_) => return Err(self.bad(mark, scope)),
        };
        if bytes.is_empty() {
            return Ok(None);
        }
        let asked = match self.marks.act(mark) {
            Some(Act::Picture(size)) => size,
            _ => Size::default(),
        };
        // The same bytes in the same place need not be looked at again.
        let place = (bytes.as_ptr().addr(), bytes.len());
        let n = match self.media.places.get(&place) {
            Some(n) => *n,
            None => {
                let look = Look::of(bytes).ok_or_else(|| self.bad(mark, scope))?;
                let sum = (crc32fast::hash(bytes), bytes.len());
                let Media { all, sums, .. } = &self.media;
                let same = |n: &&usize| all.get(**n).is_some_and(|m| m.bytes == bytes);
                let known = sums
                    .get(&sum)
                    .and_then(|some| some.iter().find(same))
                    .copied();
                let n = match known {
                    Some(n) => n,
                    None => {
                        self.wrote(bytes.len())?;
                        let n = self.media.all.len();
                        let name = format!("{}-{}", self.tag, n + 1);
                        self.media.all.push(Medium { bytes, look, name });
                        self.media.sums.entry(sum).or_default().push(n);
                        n
                    }
                };
                self.media.places.insert(place, n);
                n
            }
        };
        self.here.insert(n);
        let Some(media) = self.media.all.get(n) else {
            return Ok(None);
        };
        let (width, height) = media.look.fit(asked, room);
        Ok(Some((media.name.clone(), width, height)))
    }

    /// What the part that was just written says of its pictures.
    fn links(&mut self) -> Vec<Link> {
        std::mem::take(&mut self.here)
            .into_iter()
            .filter_map(|n| self.media.all.get(n))
            .map(|m| Link {
                id: m.name.clone(),
                kind: "image",
                target: format!("{}.{}", m.name, m.look.format.extension()),
            })
            .collect()
    }
}
