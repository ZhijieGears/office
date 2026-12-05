package ops

import (
	"strconv"
	"strings"
)

// ShiftFormula moves the relative references of a shared formula from its master cell to a cell dRows down and
// dCols right (ISO/IEC 29500-1 18.3.1.40: the formula of the other cells is derived from the master's).
// String literals, quoted sheet names and structured references are left alone; a reference that leaves the
// sheet becomes #REF!.
func ShiftFormula(f string, dRows, dCols int) string {
	if dRows == 0 && dCols == 0 {
		return f
	}
	var b strings.Builder
	tokStart := -1
	flush := func(end int) {
		if tokStart < 0 {
			return
		}
		tok := f[tokStart:end]
		next := byte(0)
		if end < len(f) {
			next = f[end]
		}
		prev := byte(0)
		if tokStart > 0 {
			prev = f[tokStart-1]
		}
		b.WriteString(shiftToken(tok, prev, next, f, tokStart, end, dRows, dCols))
		tokStart = -1
	}
	for i := 0; i < len(f); i++ {
		c := f[i]
		switch {
		case c == '"' || c == '\'':
			flush(i)
			j := i + 1
			for j < len(f) {
				if f[j] == c {
					if j+1 < len(f) && f[j+1] == c {
						j += 2
						continue
					}
					break
				}
				j++
			}
			end := min(j+1, len(f))
			b.WriteString(f[i:end])
			i = end - 1
		case c == '[':
			flush(i)
			depth, j := 0, i
			for ; j < len(f); j++ {
				if f[j] == '[' {
					depth++
				} else if f[j] == ']' {
					depth--
					if depth == 0 {
						break
					}
				}
			}
			end := min(j+1, len(f))
			b.WriteString(f[i:end])
			i = end - 1
		case isTokenByte(c):
			if tokStart < 0 {
				tokStart = i
			}
		default:
			flush(i)
			b.WriteByte(c)
		}
	}
	flush(len(f))
	return b.String()
}

func isTokenByte(c byte) bool {
	return c == '$' || c == '_' || c == '.' || c == '\\' || c >= 'A' && c <= 'Z' || c >= 'a' && c <= 'z' || c >= '0' && c <= '9'
}

func shiftToken(tok string, prev, next byte, f string, start, end, dRows, dCols int) string {
	if next == '(' || next == '!' {
		return tok
	}
	if col, colAbs, row, rowAbs, ok := splitRef(tok); ok {
		if !colAbs {
			col += dCols
		}
		if !rowAbs {
			row += dRows
		}
		if col < 1 || col > 16384 || row < 1 || row > 1048576 {
			return "#REF!"
		}
		return dollar(colAbs) + colName(col) + dollar(rowAbs) + strconv.Itoa(row)
	}
	rangeNeighbour := next == ':' || prev == ':'
	if !rangeNeighbour {
		return tok
	}
	if col, abs, ok := splitCol(tok); ok && neighbourIs(f, start, end, prev, next, func(t string) bool { _, _, ok := splitCol(t); return ok }) {
		if !abs {
			col += dCols
		}
		if col < 1 || col > 16384 {
			return "#REF!"
		}
		return dollar(abs) + colName(col)
	}
	if row, abs, ok := splitRow(tok); ok && neighbourIs(f, start, end, prev, next, func(t string) bool { _, _, ok := splitRow(t); return ok }) {
		if !abs {
			row += dRows
		}
		if row < 1 || row > 1048576 {
			return "#REF!"
		}
		return dollar(abs) + strconv.Itoa(row)
	}
	return tok
}

func neighbourIs(f string, start, end int, prev, next byte, test func(string) bool) bool {
	if next == ':' {
		j := end + 1
		for j < len(f) && isTokenByte(f[j]) {
			j++
		}
		return test(f[end+1 : j])
	}
	j := start - 1
	k := j
	for k > 0 && isTokenByte(f[k-1]) {
		k--
	}
	return prev == ':' && test(f[k:j])
}

func dollar(abs bool) string {
	if abs {
		return "$"
	}
	return ""
}

func splitRef(t string) (col int, colAbs bool, row int, rowAbs bool, ok bool) {
	c, cAbs, rest, ok1 := takeCol(t)
	if !ok1 || rest == "" {
		return 0, false, 0, false, false
	}
	r, rAbs, ok2 := splitRow(rest)
	if !ok2 {
		return 0, false, 0, false, false
	}
	return c, cAbs, r, rAbs, true
}

func takeCol(t string) (int, bool, string, bool) {
	abs := strings.HasPrefix(t, "$")
	if abs {
		t = t[1:]
	}
	i, col := 0, 0
	for i < len(t) && i < 4 && (t[i] >= 'A' && t[i] <= 'Z' || t[i] >= 'a' && t[i] <= 'z') {
		col = col*26 + int(t[i]|0x20-'a'+1)
		i++
	}
	if i == 0 || i > 3 || col > 16384 {
		return 0, false, "", false
	}
	return col, abs, t[i:], true
}

func splitCol(t string) (int, bool, bool) {
	c, abs, rest, ok := takeCol(t)
	return c, abs, ok && rest == ""
}

func splitRow(t string) (int, bool, bool) {
	abs := strings.HasPrefix(t, "$")
	if abs {
		t = t[1:]
	}
	if t == "" {
		return 0, false, false
	}
	for i := 0; i < len(t); i++ {
		if t[i] < '0' || t[i] > '9' {
			return 0, false, false
		}
	}
	r, err := strconv.Atoi(t)
	return r, abs, err == nil && r >= 1
}
