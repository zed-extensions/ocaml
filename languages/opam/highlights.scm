; Highlights for opam files (Zed captures; last match wins for equal spans)
; Comments
(comment) @comment

; Identifiers (generic fallback placed before keyword rules)
(ident) @variable

; Keywords (field names and section kinds)
(variable
  name: (ident) @keyword)

(section
  kind: (ident) @keyword)

; Filter scope constants
(filter_ident) @constant.builtin

; Strings
(string) @string

(escape_sequence) @string.escape

(interpolation
  "%{" @punctuation.special
  (interpolation_content)? @variable
  "}%" @punctuation.special)

; Numbers
(int) @number

; Booleans
(bool) @boolean

; Operators
(relop) @operator

(pfxop) @operator

(envop) @operator

"&" @operator

"|" @operator

; Punctuation
[
  "{"
  "}"
] @punctuation.bracket

[
  "["
  "]"
] @punctuation.bracket

[
  "("
  ")"
] @punctuation.bracket

":" @punctuation.delimiter
