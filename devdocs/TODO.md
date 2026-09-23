# TODO

## Versioning plan

The current tagged baseline is `v0.1.0`. `Cargo.toml` is the source of truth for
the version; Clap's `--version` output derives from it, while `Cargo.lock` and
the `man/lat.1` header must carry the same version.

- Cut the next release as `0.2.0`. The accumulated changes since `v0.1.0`
  include intentional CLI, default-mode, error-reporting, range, and output
  changes, so they should not ship as a `0.1.x` patch.
- While the project is `0.x`, increment the minor version for intentional
  command-line, default, output-format, or exit-status changes. Backward
  compatibility is not promised between those minor releases.
- Increment the patch version for fixes that restore documented behavior and
  for documentation-only releases that do not intentionally alter the
  interface.
- Describe every user-visible CLI, default, output, or exit-status change in
  the release notes, including removals and renames.
- Consider `1.0.0` after the core range syntax, default mode, separator format,
  error behavior, and compatibility policy are stable enough to maintain.

Release checklist:

1. Review `v<previous>..HEAD` and choose the version from the rules above.
2. Update `Cargo.toml`, refresh `Cargo.lock`, and update the `man/lat.1` header.
3. Run formatting, Clippy with warnings denied, the full nextest suite, the
   release build, and `mandoc -Tlint man/lat.1`.
4. Verify that `lat --version`, `Cargo.toml`, `Cargo.lock`, and the rendered man
   page all report the same version.
5. Commit the release metadata, then create the matching annotated
   `v<major>.<minor>.<patch>` tag.

## Parked: infinitely customizable errors and exit codes

Maybe 2027 will be the year of infinitely customizable output routing and exit
codes. Until then, this is a deliberately parked design sketch, not planned CLI.

One possible grammar looked like:

```text
--errors any-missing:42:o,read:99:e,syntax:0:n,output:e:66,...
```

Event selectors:

- `any-missing`
- `all-missing`
- `read`
- `syntax`
- `permission`
- `output`
- `other`

Exit-status selectors or combinators:

- `exit-code-sum` — questionable because it could cross into reserved codes
- `exit-code-lt`
- `exit-code-gt`
- `exit-code-mask`
- literal integer exit codes

Output destinations:

- `e` — standard error
- `o` — standard output
- `n` — `/dev/null`

This is parked because the grammar, aggregation rules, precedence, reserved
exit-code behavior, and error handling for the error-handling configuration
would outweigh any demonstrated need. The current `--errors=banner|stderr`
interface remains intentionally small.
