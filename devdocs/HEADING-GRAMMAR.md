# Heading Template Grammar

This document describes the templates used with `--heading=TEMPLATE`.

## EBNF

```ebnf
(* ── lat heading template language ── *)

template        = { element } ;

element         = LITERAL
                | escape
                | placeholder
                | terminal-only ;

LITERAL         = ? any character except '\' and '{' ? ;


(* ── Escape sequences (top-level) ── *)

escape          = '\' , escape-code ;

escape-code     = 'a'                            (* BEL  U+0007 *)
                | 'b'                            (* BS   U+0008 *)
                | 'f'                            (* FF   U+000C *)
                | 'n'                            (* LF   U+000A *)
                | 'r'                            (* CR   U+000D *)
                | 't'                            (* TAB  U+0009 *)
                | 'v'                            (* VT   U+000B *)
                | '\\'                           (* literal backslash *)
                | '{'                            (* literal open brace *)
                | 'R'                            (* platform newline: LF or CRLF *)
                | 'u' , HEXDIG , HEXDIG , HEXDIG , HEXDIG ;

HEXDIG          = '0'-'9' | 'a'-'f' | 'A'-'F' ;


(* ── Placeholders ── *)

placeholder     = '{' , ph-body , '}' ;

terminal-only   = '{{' , ph-body , '}}' ;

ph-body         = path-ph
                | line-ph
                | repeat-fill
                | repeat-fill-min
                | repeat-fixed ;


(* ── Path placeholders ── *)

path-ph         = (* empty *)                    (* full path             {}   *)
                | '/'                            (* basename              {/}  *)
                | '//'                           (* parent directory      {//} *)
                | '.'                            (* path without ext      {.}  *)
                | '/.'                           (* basename without ext  {/.} *)
                ;


(* ── Line-number placeholders ── *)

line-ph         = '#' , line-id ;

line-id         = 'B'                            (* range begin line *)
                | 'E'                            (* range end line *)
                | 'C'                            (* lines in range *)
                | 'T'                            (* total lines in file *)
                ;


(* ── Repeat placeholders (prefix syntax) ── *)
(*                                                                         *)
(*   The count or '*' comes BEFORE the text to repeat.  This avoids        *)
(*   ambiguity with path and line placeholders that would occur if the      *)
(*   operator were a suffix (e.g. {#B*25} could be "repeat #B" or a line   *)
(*   placeholder variant).  With prefix syntax the first character after    *)
(*   '{' fully determines the placeholder kind:                            *)
(*                                                                         *)
(*     }        → path (full)       {/} {//} {.} {/.} → path variants     *)
(*     #        → line number       {*…}  → repeat-fill                    *)
(*     -        → repeat-fill-min   digit → repeat-fixed                   *)
(*     everything else → error                                             *)
(*                                                                         *)

repeat-fill     = '*' , ph-text ;                (* {*─}   fill to terminal width *)

repeat-fill-min = '-' , INTEGER , '*' , ph-text ; (* {-2*─} fill, min 2 repeats *)

repeat-fixed    = INTEGER , '*' , ph-text ;      (* {3*─}  repeat N times *)

ph-text         = ph-char , { ph-char } ;        (* one or more characters *)

ph-char         = ? any character except '}' and '\' ?
                | '\}'                           (* literal } in repeat text *)
                | '\\'                           (* literal \ in repeat text *)
                ;

INTEGER         = DIGIT , { DIGIT } ;

DIGIT           = '0'-'9' ;
```

## Dispatch table

After the opening `{` or `{{`, the parser determines the placeholder kind
from the first character of the body:

| First char | Kind           | Examples                |
|------------|----------------|-------------------------|
| `}`        | path (full)    | `{}`                    |
| `/`        | path variant   | `{/}` `{//}` `{/.}`    |
| `.`        | path (no ext)  | `{.}`                   |
| `#`        | line number    | `{#B}` `{#C}` `{#T}`   |
| `*`        | repeat-fill    | `{*─}` `{*=}`           |
| `-`        | repeat-fill-min | `{-2*─}` `{-4*=}`      |
| `0`–`9`    | repeat-fixed   | `{3*─}` `{40*=}`       |
| other      | **error**      |                         |

The doubled form expands like the single form when stdout is a terminal and
is omitted otherwise. Both forms are validated even when stdout is redirected.

## Escape context

Escapes behave differently at the top level vs inside placeholders:

- **Top-level**: full set — `\a \b \f \n \r \t \v \\ \{ \R \uNNNN`
- **Inside placeholders**: only `\}` (literal `}`) and `\\` (literal `\`).
  A bare `\` before any other character is kept as a literal `\`.

## Built-in heading

```
\R─── {} ({#C} shown / {#T} total){{1* }}{{-3*─}}\R
```

On a terminal, the heading includes an expanding right border:

```

─── filename.txt (42 shown / 100 total) ─────────────
```

When stdout is redirected, the right border and its leading space are omitted:

```text

─── filename.txt (42 shown / 100 total)
```
