package ops

import "github.com/ZhijieGears/office/gen"

// ogen v1.27.0 generates no constants for an x-extensible-enum.
const (
	ProblemNotPackage   gen.FileProblem = "not_package"
	ProblemEncrypted    gen.FileProblem = "encrypted"
	ProblemLegacy       gen.FileProblem = "legacy"
	ProblemKind         gen.FileProblem = "kind"
	ProblemTooLarge     gen.FileProblem = "too_large"
	ProblemTooManyParts gen.FileProblem = "too_many_parts"
	ProblemRatio        gen.FileProblem = "ratio"
	ProblemPartName     gen.FileProblem = "part_name"
	ProblemDTD          gen.FileProblem = "dtd"
	ProblemMalformed    gen.FileProblem = "malformed"
	ProblemMarker       gen.FileProblem = "marker"
)

var Problems = []gen.FileProblem{ProblemNotPackage, ProblemEncrypted, ProblemLegacy, ProblemKind, ProblemTooLarge, ProblemTooManyParts, ProblemRatio, ProblemPartName, ProblemDTD, ProblemMalformed, ProblemMarker}

const (
	RevInsert        gen.RevisionKind = "insert"
	RevDelete        gen.RevisionKind = "delete"
	RevMoveFrom      gen.RevisionKind = "move_from"
	RevMoveTo        gen.RevisionKind = "move_to"
	RevFormat        gen.RevisionKind = "format"
	RevParagraph     gen.RevisionKind = "paragraph"
	RevParagraphMark gen.RevisionKind = "paragraph_mark"
	RevRowInsert     gen.RevisionKind = "row_insert"
	RevRowDelete     gen.RevisionKind = "row_delete"
	RevCellInsert    gen.RevisionKind = "cell_insert"
	RevCellDelete    gen.RevisionKind = "cell_delete"
	RevTable         gen.RevisionKind = "table"
	RevSection       gen.RevisionKind = "section"
	RevNumbering     gen.RevisionKind = "numbering"
)

var RevisionKinds = []gen.RevisionKind{RevInsert, RevDelete, RevMoveFrom, RevMoveTo, RevFormat, RevParagraph, RevParagraphMark, RevRowInsert, RevRowDelete, RevCellInsert, RevCellDelete, RevTable, RevSection, RevNumbering}

const (
	RemovedMacros     gen.RemovedKind = "macros"
	RemovedExternal   gen.RemovedKind = "external"
	RemovedEmbedded   gen.RemovedKind = "embedded"
	RemovedHyperlinks gen.RemovedKind = "hyperlinks"
	RemovedMetadata   gen.RemovedKind = "metadata"
	RemovedRevisions  gen.RemovedKind = "revisions"
	RemovedComments   gen.RemovedKind = "comments"
	RemovedHidden     gen.RemovedKind = "hidden"
	RemovedNotes      gen.RemovedKind = "notes"
	RemovedPersonal   gen.RemovedKind = "personal"
	RemovedLabels     gen.RemovedKind = "labels"
)

var RemovedKinds = []gen.RemovedKind{RemovedMacros, RemovedExternal, RemovedEmbedded, RemovedHyperlinks, RemovedMetadata, RemovedRevisions, RemovedComments, RemovedHidden, RemovedNotes, RemovedPersonal, RemovedLabels}

type RequestError struct{ Detail string }

func (e *RequestError) Error() string { return e.Detail }
