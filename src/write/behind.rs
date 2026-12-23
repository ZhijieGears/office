//! The parts a sheet has besides its rows: notes, pictures, charts, a table.

use std::io::Write;

use super::{HEAD, MAIN, OFFICE, letters};
use crate::picture::{Look as Picture, blip};
use crate::xml::escape;

pub(crate) const SHEETS: &str =
    "http://schemas.openxmlformats.org/drawingml/2006/spreadsheetDrawing";
const DRAWING: &str = "http://schemas.openxmlformats.org/drawingml/2006/main";
const CHART: &str = "http://schemas.openxmlformats.org/drawingml/2006/chart";
/// What a sheet has behind its rules, in this order (ISO/IEC 29500-1 18.3.1.99).
#[cfg(any(feature = "edit", feature = "template"))]
const BEHIND: [&str; 24] = [
    "hyperlinks",
    "printOptions",
    "pageMargins",
    "pageSetup",
    "headerFooter",
    "rowBreaks",
    "colBreaks",
    "customProperties",
    "cellWatches",
    "ignoredErrors",
    "smartTags",
    "drawing",
    "legacyDrawing",
    "legacyDrawingHF",
    "drawingHF",
    "picture",
    "oleObjects",
    "controls",
    "webPublishItems",
    "tableParts",
    "extLst",
    // Controls and objects may stand there in several ways.
    "AlternateContent",
    "Choice",
    "Fallback",
];

/// What stands behind an element.
#[cfg(any(feature = "edit", feature = "template"))]
pub(crate) fn behind(element: &str) -> &'static [&'static str] {
    let at = BEHIND.iter().position(|b| *b == element);
    at.and_then(|at| BEHIND.get(at + 1..)).unwrap_or_default()
}

#[cfg(any(feature = "edit", feature = "template"))]
pub(crate) fn is_among(names: &[&str], tag: crate::xml::Tag<'_>) -> bool {
    names.iter().any(|n| n.as_bytes() == tag.local())
}

/// Units of Office files in a pixel.
pub(crate) const PIXEL: u32 = 9525;

/// What sort of chart.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub enum ChartKind {
    /// Bars that stand.
    #[default]
    Columns,
    /// Bars that lie, for long names.
    Bars,
    /// Lines, for what goes on in time.
    Lines,
    /// Lines with what is below them filled.
    Areas,
    /// Parts of a whole: only the first of the values is shown.
    Pie,
}

/// A chart of the rows of its sheet. It changes with them.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Chart {
    /// What sort.
    pub kind: ChartKind,
    /// What stands above it.
    pub title: String,
    /// The column with what stands at the axis, from 0.
    pub labels: usize,
    /// The columns with numbers; each is called what its column is.
    pub values: Vec<usize>,
    /// The values stand on each other instead of side by side.
    pub stacked: bool,
    /// The cell its upper left corner is in: the row from 1, the column from 0. Right of the rows if not said, one below the other.
    pub at: Option<(u32, usize)>,
    /// Width and height in pixels; 640 and 360 if not said.
    pub size: Option<(u32, u32)>,
}

/// Something that lies on a sheet.
pub(crate) enum Lying {
    /// A picture by its relation, no larger than this.
    Picture { id: String, size: (u32, u32) },
    /// A chart by its relation.
    Chart { id: String, size: (u32, u32) },
}

/// Puts one thing into a drawing; `n` is a number no other in it has. Rows from 1, columns from 0.
pub(crate) fn lie(n: usize, row: u32, column: usize, what: &Lying, out: &mut Vec<u8>) {
    let (Lying::Picture { size, .. } | Lying::Chart { size, .. }) = what;
    let (width, height) = *size;
    // Writing into a Vec never fails.
    let _ = write!(
        out,
        "<xdr:oneCellAnchor xmlns:xdr=\"{SHEETS}\" xmlns:a=\"{DRAWING}\"><xdr:from><xdr:col>{column}</xdr:col><xdr:colOff>{PIXEL}</xdr:colOff><xdr:row>{}</xdr:row><xdr:rowOff>{PIXEL}</xdr:rowOff></xdr:from><xdr:ext cx=\"{width}\" cy=\"{height}\"/>",
        row - 1
    );
    let _ = match what {
        Lying::Picture { id, .. } => write!(
            out,
            "<xdr:pic><xdr:nvPicPr><xdr:cNvPr id=\"{n}\" name=\"Picture {n}\"/><xdr:cNvPicPr><a:picLocks noChangeAspect=\"1\"/></xdr:cNvPicPr></xdr:nvPicPr>{}</xdr:pic>",
            blip("xdr", id, width, height)
        ),
        Lying::Chart { id, .. } => write!(
            out,
            "<xdr:graphicFrame macro=\"\"><xdr:nvGraphicFramePr><xdr:cNvPr id=\"{n}\" name=\"Chart {n}\"/><xdr:cNvGraphicFramePr/></xdr:nvGraphicFramePr><xdr:xfrm><a:off x=\"0\" y=\"0\"/><a:ext cx=\"{width}\" cy=\"{height}\"/></xdr:xfrm><a:graphic><a:graphicData uri=\"{CHART}\"><c:chart xmlns:c=\"{CHART}\" xmlns:r=\"{OFFICE}\" r:id=\"{id}\"/></a:graphicData></a:graphic></xdr:graphicFrame>"
        ),
    };
    out.extend_from_slice(b"<xdr:clientData/></xdr:oneCellAnchor>");
}

pub(crate) fn drawing(all: &[(u32, usize, Lying)]) -> Vec<u8> {
    let mut out = format!("{HEAD}<xdr:wsDr xmlns:xdr=\"{SHEETS}\">").into_bytes();
    for (n, (row, column, what)) in all.iter().enumerate() {
        lie(n + 2, *row, *column, what, &mut out);
    }
    out.extend_from_slice(b"</xdr:wsDr>");
    out
}

/// How large a picture is in a cell of so many pixels.
pub(crate) fn within(picture: Picture, width: f64, height: f64) -> (u32, u32) {
    let room = |pixels: f64| Some(((pixels - 2.0).max(4.0) * f64::from(PIXEL)) as u32);
    picture.fit(
        crate::picture::Size::default(),
        crate::picture::Size {
            width: room(width),
            height: room(height),
        },
    )
}

const COLORS: [&str; 8] = [
    "4472C4", "ED7D31", "A5A5A5", "FFC000", "5B9BD5", "70AD47", "264478", "9E480E",
];

/// The rows and columns a chart is of.
pub(crate) struct Range<'r> {
    pub sheet: &'r str,
    pub head: u32,
    pub rows: (u32, u32),
    /// Whether what stands at the axis is numbers or days.
    pub numbers: bool,
    /// How numbers are shown at the axis with the labels, and at the other.
    pub formats: [String; 2],
    /// The names of the columns, for those that have none in the sheet.
    pub named: bool,
}

pub(crate) fn chart(chart: &Chart, range: &Range<'_>) -> Vec<u8> {
    let sheet = {
        let mut out = Vec::new();
        escape(&format!("'{}'", range.sheet.replace('\'', "''")), &mut out);
        String::from_utf8(out).unwrap_or_default()
    };
    let (first, last) = range.rows;
    let cells = |column: usize| {
        let at = letters(column);
        format!("{sheet}!${at}${first}:${at}${last}")
    };
    let kind = chart.kind;
    let one = if kind == ChartKind::Pie {
        1
    } else {
        usize::MAX
    };
    let fill = |n: usize| {
        let rgb = COLORS.get(n % COLORS.len()).copied().unwrap_or("4472C4");
        format!("<a:solidFill><a:srgbClr val=\"{rgb}\"/></a:solidFill>")
    };
    let mut series = String::new();
    for (n, column) in chart.values.iter().take(one).enumerate() {
        series.push_str(&format!(
            "<c:ser><c:idx val=\"{n}\"/><c:order val=\"{n}\"/>"
        ));
        if range.named {
            series.push_str(&format!(
                "<c:tx><c:strRef><c:f>{sheet}!${}${}</c:f></c:strRef></c:tx>",
                letters(*column),
                range.head
            ));
        }
        // Colours are said one by one: some programs draw nothing where the file has no theme.
        series.push_str(&match kind {
            ChartKind::Lines => format!(
                "<c:spPr><a:ln w=\"28575\">{}<a:round/></a:ln></c:spPr>",
                fill(n)
            ),
            ChartKind::Columns | ChartKind::Bars | ChartKind::Areas => {
                format!("<c:spPr>{}</c:spPr>", fill(n))
            }
            ChartKind::Pie => (0..(last - first).min(99) as usize + 1)
                .map(|n| {
                    format!(
                        "<c:dPt><c:idx val=\"{n}\"/><c:bubble3D val=\"0\"/><c:spPr>{}</c:spPr></c:dPt>",
                        fill(n)
                    )
                })
                .collect(),
        });
        if kind == ChartKind::Lines {
            series.push_str("<c:marker><c:symbol val=\"none\"/></c:marker>");
        }
        let labels = if range.numbers { "numRef" } else { "strRef" };
        series.push_str(&format!(
            "<c:cat><c:{labels}><c:f>{}</c:f></c:{labels}></c:cat><c:val><c:numRef><c:f>{}</c:f></c:numRef></c:val>",
            cells(chart.labels),
            cells(*column)
        ));
        if kind == ChartKind::Lines {
            series.push_str("<c:smooth val=\"0\"/>");
        }
        series.push_str("</c:ser>");
    }
    let grouping = match (chart.stacked, kind) {
        (true, _) => "stacked",
        (false, ChartKind::Columns | ChartKind::Bars) => "clustered",
        (false, ChartKind::Lines | ChartKind::Areas | ChartKind::Pie) => "standard",
    };
    let axes = "<c:axId val=\"1001\"/><c:axId val=\"1002\"/>";
    let many = format!("<c:grouping val=\"{grouping}\"/><c:varyColors val=\"0\"/>{series}");
    let plot = match kind {
        ChartKind::Columns | ChartKind::Bars => {
            let way = if kind == ChartKind::Bars {
                "bar"
            } else {
                "col"
            };
            let overlap = if chart.stacked {
                "<c:overlap val=\"100\"/>"
            } else {
                ""
            };
            format!(
                "<c:barChart><c:barDir val=\"{way}\"/>{many}<c:gapWidth val=\"80\"/>{overlap}{axes}</c:barChart>"
            )
        }
        ChartKind::Lines => {
            format!("<c:lineChart>{many}<c:marker val=\"1\"/>{axes}</c:lineChart>")
        }
        ChartKind::Areas => format!("<c:areaChart>{many}{axes}</c:areaChart>"),
        ChartKind::Pie => format!(
            "<c:pieChart><c:varyColors val=\"1\"/>{series}<c:firstSliceAng val=\"0\"/></c:pieChart>"
        ),
    };
    let [labels, values] = range.formats.each_ref().map(|format| {
        let mut out = Vec::new();
        escape(if format.is_empty() { "General" } else { format }, &mut out);
        String::from_utf8(out).unwrap_or_default()
    });
    let axis = if kind == ChartKind::Pie {
        String::new()
    } else {
        // Bars that lie begin at the top, as their rows do.
        let (side, foot, way, cross) = if kind == ChartKind::Bars {
            ("l", "b", "maxMin", "max")
        } else {
            ("b", "l", "minMax", "autoZero")
        };
        let between = if kind == ChartKind::Areas {
            "midCat"
        } else {
            "between"
        };
        format!(
            "<c:catAx><c:axId val=\"1001\"/><c:scaling><c:orientation val=\"{way}\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{side}\"/><c:numFmt formatCode=\"{labels}\" sourceLinked=\"0\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"low\"/><c:crossAx val=\"1002\"/><c:crosses val=\"autoZero\"/><c:auto val=\"0\"/><c:lblAlgn val=\"ctr\"/><c:lblOffset val=\"100\"/><c:noMultiLvlLbl val=\"0\"/></c:catAx>\
             <c:valAx><c:axId val=\"1002\"/><c:scaling><c:orientation val=\"minMax\"/></c:scaling><c:delete val=\"0\"/><c:axPos val=\"{foot}\"/><c:majorGridlines><c:spPr><a:ln w=\"6350\"><a:solidFill><a:srgbClr val=\"D9D9D9\"/></a:solidFill></a:ln></c:spPr></c:majorGridlines><c:numFmt formatCode=\"{values}\" sourceLinked=\"0\"/><c:majorTickMark val=\"none\"/><c:minorTickMark val=\"none\"/><c:tickLblPos val=\"nextTo\"/><c:crossAx val=\"1001\"/><c:crosses val=\"{cross}\"/><c:crossBetween val=\"{between}\"/></c:valAx>"
        )
    };
    let mut out = format!(
        "{HEAD}<c:chartSpace xmlns:c=\"{CHART}\" xmlns:a=\"{DRAWING}\" xmlns:r=\"{OFFICE}\"><c:roundedCorners val=\"0\"/><c:chart>"
    )
    .into_bytes();
    if chart.title.is_empty() {
        out.extend_from_slice(b"<c:autoTitleDeleted val=\"1\"/>");
    } else {
        out.extend_from_slice(b"<c:title><c:tx><c:rich><a:bodyPr/><a:p><a:pPr><a:defRPr sz=\"1400\" b=\"0\"/></a:pPr><a:r><a:rPr sz=\"1400\" b=\"0\"/><a:t>");
        escape(&chart.title, &mut out);
        out.extend_from_slice(b"</a:t></a:r></a:p></c:rich></c:tx><c:overlay val=\"0\"/></c:title><c:autoTitleDeleted val=\"0\"/>");
    }
    let legend = if chart.values.len() > 1 || kind == ChartKind::Pie {
        "<c:legend><c:legendPos val=\"b\"/><c:overlay val=\"0\"/></c:legend>"
    } else {
        ""
    };
    let _ = write!(
        out,
        "<c:plotArea><c:layout/>{plot}{axis}</c:plotArea>{legend}<c:plotVisOnly val=\"1\"/><c:dispBlanksAs val=\"gap\"/></c:chart></c:chartSpace>"
    );
    out
}

/// A note at a cell: the row from 1, the column from 0.
pub(crate) type Note = (u32, usize, String);

pub(crate) fn note(row: u32, column: usize, text: &str, prefix: &str, out: &mut Vec<u8>) {
    let _ = write!(
        out,
        "<{prefix}comment ref=\"{}{row}\" authorId=\"0\"><{prefix}text><{prefix}r><{prefix}rPr><{prefix}sz val=\"9\"/><{prefix}color indexed=\"81\"/><{prefix}rFont val=\"Tahoma\"/><{prefix}family val=\"2\"/></{prefix}rPr><{prefix}t xml:space=\"preserve\">",
        letters(column)
    );
    super::characters(text, out);
    let _ = write!(
        out,
        "</{prefix}t></{prefix}r></{prefix}text></{prefix}comment>"
    );
}

pub(crate) fn comments(notes: &[Note]) -> Vec<u8> {
    let mut out = format!(
        "{HEAD}<comments xmlns=\"{MAIN}\"><authors><author></author></authors><commentList>"
    )
    .into_bytes();
    for (row, column, text) in notes {
        note(*row, *column, text, "", &mut out);
    }
    out.extend_from_slice(b"</commentList></comments>");
    out
}

/// The box a note is shown in: wide enough for some words, as high as its text needs.
pub(crate) fn note_box(id: u32, (row, column, text): &Note, out: &mut Vec<u8>) {
    let lines: usize = text
        .lines()
        .map(|l| super::wide(l).div_ceil(24).max(1))
        .sum();
    let high = lines.clamp(3, 20);
    let (top, left) = (row.saturating_sub(2), column + 1);
    let _ = write!(
        out,
        "<v:shape id=\"_x0000_s{id}\" type=\"#_x0000_t202\" style=\"position:absolute;margin-left:80pt;margin-top:5pt;width:140pt;height:{}pt;z-index:1;visibility:hidden\" fillcolor=\"#ffffe1\" o:insetmode=\"auto\"><v:fill color2=\"#ffffe1\"/><v:shadow on=\"t\" color=\"black\" obscured=\"t\"/><v:path o:connecttype=\"none\"/><v:textbox style=\"mso-direction-alt:auto\"><div style=\"text-align:left\"></div></v:textbox><x:ClientData ObjectType=\"Note\"><x:MoveWithCells/><x:SizeWithCells/><x:Anchor>{left}, 15, {top}, 10, {}, 40, {}, 4</x:Anchor><x:AutoFill>False</x:AutoFill><x:Row>{}</x:Row><x:Column>{column}</x:Column></x:ClientData></v:shape>",
        high * 12 + 6,
        left + 2,
        top as usize + high + 1,
        row - 1
    );
}

/// The boxes of all notes of a sheet. Their numbers come in blocks of 1024 from `block` on; gives how many blocks they take.
pub(crate) fn boxes(block: u32, notes: &[Note]) -> (Vec<u8>, u32) {
    let blocks = notes.len() as u32 / 1023 + 1;
    let all: Vec<String> = (block..block + blocks).map(|n| n.to_string()).collect();
    let mut out = format!(
        "<xml xmlns:v=\"urn:schemas-microsoft-com:vml\" xmlns:o=\"urn:schemas-microsoft-com:office:office\" xmlns:x=\"urn:schemas-microsoft-com:office:excel\"><o:shapelayout v:ext=\"edit\"><o:idmap v:ext=\"edit\" data=\"{}\"/></o:shapelayout>{BOX}",
        all.join(",")
    )
    .into_bytes();
    for (id, note) in (block * 1024 + 1..).zip(notes) {
        note_box(id, note, &mut out);
    }
    out.extend_from_slice(b"</xml>");
    (out, blocks)
}

pub(crate) const BOX: &str = "<v:shapetype id=\"_x0000_t202\" coordsize=\"21600,21600\" o:spt=\"202\" path=\"m,l,21600r21600,l21600,xe\"><v:stroke joinstyle=\"miter\"/><v:path gradientshapeok=\"t\" o:connecttype=\"rect\"/></v:shapetype>";

/// A column of a table: its name, and the formula and label of its total.
pub(crate) struct TableColumn {
    pub name: String,
    pub total: Option<String>,
    pub label: Option<String>,
}

pub(crate) fn table(n: usize, area: (u32, u32), columns: &[TableColumn], totals: bool) -> Vec<u8> {
    let last = letters(columns.len().saturating_sub(1));
    let (head, end) = area;
    let below = end + u32::from(totals);
    let mut out = format!(
        "{HEAD}<table xmlns=\"{MAIN}\" id=\"{n}\" name=\"Table{n}\" displayName=\"Table{n}\" ref=\"A{head}:{last}{below}\" {}><autoFilter ref=\"A{head}:{last}{end}\"/><tableColumns count=\"{}\">",
        if totals { "totalsRowCount=\"1\"" } else { "totalsRowShown=\"0\"" },
        columns.len()
    )
    .into_bytes();
    let name = |text: &str, out: &mut Vec<u8>| {
        let mut inside = Vec::new();
        super::characters(text, &mut inside);
        for b in inside {
            match b {
                b'"' => out.extend_from_slice(b"&quot;"),
                b'\n' => out.extend_from_slice(b"_x000a_"),
                _ => out.push(b),
            }
        }
    };
    for (id, column) in columns.iter().enumerate() {
        let _ = write!(out, "<tableColumn id=\"{}\" name=\"", id + 1);
        name(&column.name, &mut out);
        out.push(b'"');
        // The functions a table has a name for leave out rows hidden by hand.
        let total = column.total.as_deref().filter(|t| totals && !t.is_empty());
        if total.is_some() {
            out.extend_from_slice(b" totalsRowFunction=\"custom\"");
        }
        if let Some(label) = &column.label {
            out.extend_from_slice(b" totalsRowLabel=\"");
            name(label, &mut out);
            out.push(b'"');
        }
        if let Some(total) = total {
            out.extend_from_slice(b"><totalsRowFormula>");
            super::characters(total, &mut out);
            out.extend_from_slice(b"</totalsRowFormula></tableColumn>");
            continue;
        }
        out.extend_from_slice(b"/>");
    }
    out.extend_from_slice(b"</tableColumns><tableStyleInfo name=\"TableStyleMedium2\" showFirstColumn=\"0\" showLastColumn=\"0\" showRowStripes=\"1\" showColumnStripes=\"0\"/></table>");
    out
}
