; Run button for F# entry points: a `let` binding carrying an
; `[<EntryPoint>]` attribute runs its project via the task tagged
; `fsharp-entrypoint` (`dotnet run` in languages/fsharp/tasks.json).
;
; There is deliberately no generic top-level-`let` runnable in this
; language: plain library `.fs` files must not show a run button. Script
; files (`.fsx` / `.fsscript`) are handled by the separate `F# Script`
; language (languages/fsharp-script/runnables.scm).
;
; Node/field facts (tree-sitter-fsharp 0.3.0, verified against
; grammars/fsharp/src/node-types.json and by parsing a fixture
; `[<EntryPoint>] let main argv = ...` with tree-sitter-cli 0.26.8):
; `let_binding` lists `attribute` among its children; `attribute` contains
; an `attribute_target` whose `name:` field is a `long_identifier` holding
; an `identifier` child (`EntryPoint`).
(
  (let_binding
    (attribute
      (attribute_target
        name: (long_identifier
          (identifier) @entrypoint_name)))
    name: (identifier) @run)
  (#eq? @entrypoint_name "EntryPoint")
  (#set! tag fsharp-entrypoint))
