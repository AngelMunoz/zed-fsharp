; Run button for F# scripts: a top-level `let` binding in a script runs the
; whole file via the task tagged `fsharp-script`
; (`dotnet fsi $ZED_FILE` in languages/fsharp-script/tasks.json).
;
; Only bindings that are direct children of `source_file` match (bindings
; inside a `type` or indented `let` expression do not). This language covers
; `.fsx` / `.fsscript` only (see config.toml path_suffixes), so the button
; never appears in plain `.fs` project files.
;
; Node/field facts (tree-sitter-fsharp 0.3.0, grammars/fsharp/src/node-types.json):
; `source_file` (root) lists `let_binding` among its children.
(
  (source_file
    (let_binding) @run)
  (#set! tag fsharp-script))
