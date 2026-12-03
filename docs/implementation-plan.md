# F# Zed Extension Implementation Plan

Status: planned, not implemented. Base commit: `d6b46a9` on `AngelMunoz/zed-fsharp:main`.
Scope: A1-A4, B1-B8, C2-C5. Out of scope: A5 (MCP context server), A6 (docs providers),
C1 (snippets), `language_server_additional_*` callbacks (this extension owns `fsautocomplete`).

Roles: parent agent (muse-wonder-1.0) is designer, reviewer, and gate judge. Implementation
and verification are dispatched to faster subagents in isolated worktrees. No subagent pushes.
The parent merges a phase only after its gate passes, then commits/pushes to the fork.

Prioritization: cheap, high-certainty wins first (config plumbing, declarative files),
then medium work (labels, grammar sync), then uncertain work (runnables, slash commands).

---

## 1. Hard facts (verified, not assumed)

### 1.1 Repository state

- Only 33 tracked files. Rust code is 4 files: [src/lib.rs](../src/lib.rs),
  [src/fsac.rs](../src/fsac.rs), [src/netcoredbg.rs](../src/netcoredbg.rs),
  [src/dotnet_locator.rs](../src/dotnet_locator.rs). No committed tests anywhere.
- CI is release-only ([.github/workflows/release.yml](../.github/workflows/release.yml),
  tag push via `zed-extension-action`). There is no PR/build CI, so every phase gate below
  is a local command the verifier must actually run and report.
- `cargo 1.100.1`; installed targets include `wasm32-wasip2` (the Zed extension target).
  `cargo check` passes with 2 pre-existing warnings in `src/fsac.rs` (unused `Os`, `os`).
- Installed editor: Zed 1.31.0. Dev-extension install is the only in-editor smoke test.
- `grammars/` in the working tree is ignored build output (`.gitignore`), not source.

### 1.2 Current extension behavior ([src/lib.rs](../src/lib.rs))

- Implements 7 trait callbacks: `language_server_command` (line 100),
  `language_server_initialization_options` (line 137), `get_dap_binary` (169),
  `dap_request_kind` (185), `dap_config_to_scenario` (193),
  `dap_locator_create_scenario` (197), `run_dap_locator` (210).
- `FsAutocompleteInitOptions` (lines 20-33) hardcodes 10 FSAC fields, serialized
  `PascalCase`, deep-merged with user `lsp.fsautocomplete.initialization_options`
  (lines 156-164, `merge` at 224). User keys win per key.
- `language_server_command` reads `LspSettings.settings` only to extract
  `fsac_custom_path` / `fsac_custom_args` (lines 35-46, 117-120), then discards it.
  Nothing is forwarded to FSAC as workspace configuration.
- Known mismatch: [extension.toml:11](../extension.toml) declares the schema key
  `fsac_custom_arguments`, but code and README use `fsac_custom_args`. The schema key
  is wrong and must be aligned in Phase 1.

### 1.3 Zed API facts (`zed_extension_api = "0.7.0"`, latest on crates.io)

Trait signatures (crate `src/extension_api.rs:69-262`):

- A1: `fn language_server_workspace_configuration(&mut self, id: &LanguageServerId, worktree: &Worktree) -> Result<Option<serde_json::Value>>`, default `Ok(None)`.
- A2: `fn label_for_completion(&self, id: &LanguageServerId, completion: Completion) -> Option<CodeLabel>`, default `None`.
- A3: `fn label_for_symbol(&self, id: &LanguageServerId, symbol: Symbol) -> Option<CodeLabel>`, default `None`.
- A4: `fn run_slash_command(&self, command: SlashCommand, args: Vec<String>, worktree: Option<&Worktree>) -> Result<SlashCommandOutput, String>` and `fn complete_slash_command_argument(&self, command: SlashCommand, args: Vec<String>) -> Result<Vec<SlashCommandArgumentCompletion>, String>`.

Host facts:

- `LspSettings` (`wit/since_v0.2.0/settings.rs:13-20`) has exactly `binary`,
  `initialization_options`, `settings`. `LspSettings::for_worktree(name, worktree)`
  reads `lsp.<name>` from Zed settings.
- Zed's adapter (`crates/language_extension/src/extension_lsp_adapter.rs:331-355`)
  returns `{}` when the callback returns `None`; the returned JSON is the workspace
  configuration handed to the server. Canonical implementation (Zed's html extension)
  is `LspSettings::for_worktree(...)?.settings` forwarded verbatim.
- Label inputs: `Completion { label, label_details?, detail?, kind?, insert_text_format? }`
  and `Symbol { kind, name }` (`wit/since_v0.6.0/lsp.wit`). Note: no detail text and
  no container name reaches A3 in API 0.7.0, so symbol labels can only reformat
  `name` by `kind`.
- `CodeLabel { code: String, spans: Vec<CodeLabelSpan>, filter_range: Range }`
  (`wit/since_v0.6.0/extension.wit:109-116`). Zed tree-sitter-parses `code` with the
  language grammar and displays only the listed spans; `filter_range` must index
  into the *displayed* text and is used for completion filtering. Returning `None`
  keeps Zed's default label, so A2/A3 can bail out safely per item.
- A4 manifest: `[slash_commands.<name>]` with fields `description: String` and
  `requires_argument: bool` (Zed `crates/extension/src/extension_manifest.rs`,
  `SlashCommandManifestEntry`). `SlashCommand { name, description, tooltip_text, requires_argument }`;
  output is `SlashCommandOutput { text, sections: [{ range, label }] }`.
- A4 RISK (hard fact): current Zed docs (`docs/src/extensions/slash-commands.md`)
  state extension slash commands have been *removed* and redirect to MCP extensions,
  while API 0.7.0 still exposes the callbacks and the manifest still parses.
  Therefore A4 starts as a support spike on Zed 1.31.0, not a straight implementation.

### 1.4 FSAC configuration facts (ionide/FsAutoComplete, main)

- FSAC deserializes the same DTO two ways (`AdaptiveFSharpLspServer.fs`):
  `Initialize` reads `initializationOptions` as a flat `FSharpConfigDto` (line 649);
  `WorkspaceDidChangeConfiguration` reads `p.Settings` as `FSharpConfigRequest`
  = `{ FSharp: FSharpConfigDto }` (lines 2207-2210) and merges it over the running
  config (`AddDto`, line 2217-2222). So A1 must wrap fields in a `FSharp` object;
  the init channel must stay flat. Both channels accept partial objects.
- `FSharpConfigDto` (`LspHelpers.fs:802-854`) has 51 optional fields. Casing in JSON
  is `PascalCase` for top-level fields; nested `InlayHints` fields are camelCase
  (`typeAnnotations`, `parameterNames`, `disableLongTooltip`); nested `Fsac` fields
  are `CachedTypeCheckCount` (int64) and `ParallelReferenceResolution` (bool).
  Implementation must preserve user-supplied keys verbatim and never rename them.
- FSAC code defaults (`FSharpConfig.Default`, `LspHelpers.fs:1018-1070`) differ from
  both this extension's hardcoded init defaults and FSAC's own docs. Examples:
  code default `Linter = false`, `KeywordsAutocomplete = false`,
  `ResolveNamespaces = false`, `AutomaticWorkspaceInit = false`, while this
  extension forces `AutomaticWorkspaceInit = true` and enables the unused-open /
  unused-declaration analyzers and all stub generators. The plan does not silently
  change user-visible defaults; discrepancies are flagged per B item.
- FSAC reads no other settings shape: unknown top-level keys in the `FSharp`
  object are ignored by the deserializer, so stripping bootstrap keys
  (`fsac_custom_path`, `fsac_custom_args`) before forwarding is hygiene, not
  correctness, but the plan does it anyway.

### 1.5 Zed declarative facts (C2-C5)

- Language dirs: each `languages/<dir>/config.toml` requires `name` and `grammar`;
  `path_suffixes` are bare suffixes without dot and support no globs
  (Zed docs, Language Extensions). Current languages: `FSharp`
  (`fs, fsx, fsscript`), `F# Signature` (`fsi`), `F# Project File` (`fsproj`,
  grammar `xml`).
- [extension.toml:32-35](../extension.toml) already pins
  `grammars.xml = tree-sitter-grammars/tree-sitter-xml@863dbc3` (`path = "xml"`),
  so C2 needs config/query files only, no new grammar pin.
- Task templates can be provided per language in `languages/<lang>/tasks.json`
  (Zed docs, Tasks: "by language extension"). Schema fields include `label`,
  `command`, `args`, `env`, `cwd`, `use_new_terminal`, `allow_concurrent_runs`,
  `reveal`, `hide`, `shell`, `show_summary`, `show_command`, `save`, `tags`.
  Variables include `$ZED_FILE`, `$ZED_WORKTREE_ROOT`, `$ZED_RELATIVE_FILE`,
  `$ZED_DIRNAME`, `$ZED_STEM`, `$ZED_SYMBOL`, `$ZED_CUSTOM_<capture>`. Existing example:
  [languages/fsproj/tasks.json](../languages/fsproj/tasks.json).
- Runnables: `languages/<lang>/runnables.scm`; `@run` marks the run-button node,
  other non-underscore captures become `ZED_CUSTOM_*` env vars, `(#set! tag <name>)`
  binds the runnable to tasks whose `tags` contain `<name>` (Zed docs, Language
  Extensions: Runnable code detection). No `runnables.scm` exists in this repo yet.
- Grammar sync: `languages/fsharp/*.scm` are byte-identical to
  `queries/zed/*.scm` and `languages/fsharp-signature/*.scm` to
  `queries/zed/signature/*.scm` in `MangelMaxime/tree-sitter-fsharp` at the pinned
  commit (verified by blob hash at `v0.3.0 = b044f21`). Upstream releases are tags
  `v0.1.0, v0.2.0, v0.2.1, v0.3.0`; upstream also has a `build.sh zed-extension`
  automation that opens PRs to the upstream repo, which this fork cannot rely on.

---

## 2. Locked design decisions

1. **One defaults builder.** A pure function in a new `src/config.rs` builds the
   FSAC field object once. Init options return it flat; workspace configuration
   returns `{ "FSharp": <same object> }`. No duplicated field lists.
2. **Canonical user shape.** Users write FSAC options under
   `lsp.fsautocomplete.settings.FSharp`. For backward tolerance, bare FSAC fields
   placed directly under `settings` are also treated as the `FSharp` object.
   Bootstrap keys (`fsac_custom_path`, `fsac_custom_args`) are read from
   `settings` as today and stripped from the forwarded payload.
3. **Precedence.** Extension defaults < user `settings.FSharp`. User
   `initialization_options` remain supported and are applied by FSAC at startup;
   workspace values then merge over them via FSAC's `AddDto`. README will state
   `settings.FSharp` is the canonical location. User keys are never renamed.
4. **Defaults policy.** Phase 1 keeps today's 10 hardcoded init values as the
   shared defaults (no silent behavior change). Any default change proposed by
   a B item needs an explicit gate decision recorded in the phase report.
5. **Labels are conservative.** A2/A3 return `None` whenever the item lacks the
   data needed to build a strictly better label. Filtering must still match the
   plain name, so `filter_range` always covers exactly the label text.
6. **C2 shape.** One new language `languages/msbuild/` named `MSBuild`, grammar
   `xml`, suffixes `props`, `targets`, `slnx`. The existing `F# Project File`
   language and its name stay untouched (renaming a language breaks user
   settings that reference it).
7. **A4 is spike-gated.** No slash-command code is written until the spike proves
   Zed 1.31.0 actually invokes extension slash commands. If removed, A4 closes
   as a documented deferral pointing at MCP (A5, out of scope).
8. **No subagent pushes.** Workers produce changes in isolated worktrees plus an
   evidence report. The parent reviews diffs, runs the gate, merges, commits,
   and pushes.

## 3. B1-B8 field matrix (all forwarded by A1; per-item work is docs + fixtures)

Types are FSAC DTO types. "FSAC default" is `FSharpConfig.Default` in code.

| ID | Fields (exact JSON names) | Types | FSAC default |
|---|---|---|---|
| B1 | `EnableAnalyzers`, `AnalyzersPath`, `IncludeAnalyzers`, `ExcludeAnalyzers` | bool, string[], string[], string[] | false, [], [], [] |
| B2 | `Linter`, `LinterConfig` | bool, string? | false (docs recommend true; gate decision) |
| B3 | `CodeLenses: { Signature: {Enabled}, References: {Enabled} }`, `InlayHints: { typeAnnotations, parameterNames, disableLongTooltip }`, `PipelineHints: { Enabled, Prefix }` | nested bools | lenses on/on; hints on/on/on |
| B4 | `KeywordsAutocomplete`, `ExternalAutocomplete`, `FullNameExternalAutocomplete`, `SimplifyNameAnalyzer`, `ResolveNamespaces` | bool | all false |
| B5 | `UnionCaseStubGenerationBody`, `RecordStubGenerationBody`, `InterfaceStubGenerationObjectIdentifier`, `InterfaceStubGenerationMethodBody`, `AbstractClassStubGenerationObjectIdentifier`, `AbstractClassStubGenerationMethodBody` | string | bodies `failwith "Not Implemented"`, identifiers `this` |
| B6 | `FSIExtraParameters` (deprecated combo), `FSIExtraInteractiveParameters`, `FSIExtraSharedParameters`, `FSICompilerToolLocations`, `DotNetRoot`, `UseSdkScripts` | string[], string | [], SDK root, true |
| B7 | `WorkspaceModePeekDeepLevel`, `ExcludeProjectDirectories`, `DisableInMemoryProjectReferences`, `GenerateBinlog` | int, string[], bool, bool | 2, [], false, false |
| B8 | `Fsac: { CachedTypeCheckCount, ParallelReferenceResolution }`, `EnableReferenceCodeLens`, `IndentationSize`, `LineLens: { Enabled, Prefix }`, `TooltipMode`, `Notifications: { Trace, TraceNamespaces, BackgroundServiceProgress }` | mixed | 200, true, false, 4, `never`, `full` |

Also forwarded without dedicated B items: analyzer exclusions
(`UnusedOpensAnalyzerExclusions`, etc.), `DisableInMemoryProjectReferences`
is B7, `TooltipShowDocumentationLink` already an init default. Generic JSON
forwarding means unknown/future FSAC fields pass through untested; only the
fields above get fixtures and README coverage.

## 4. Phases (cheap to complex)

### Phase 0 - Baseline harness (prerequisite, S)

Deliverables: `src/config.rs` skeleton with pure builder stubs, `#[cfg(test)]`
unit tests in the same file, sample settings fixtures as inline JSON in tests.

Facts that force this shape: the repo has zero tests, and callback bodies call
host functions (`LspSettings::for_worktree`) that cannot run off-editor, so all
testable logic must be pure JSON-in/JSON-out functions.

Gate: `cargo test` runs (even if only harness tests), `cargo check` clean,
baseline behavior snapshot: builder output for "no user settings" equals the
current 10-field init object (PascalCase keys, exact values from
[src/lib.rs:142-154](../src/lib.rs)).

### Phase 1 - A1 + B1-B8 config plumbing (S, highest value)

Deliverables:

- `language_server_workspace_configuration` in [src/lib.rs](../src/lib.rs)
  returning `Some(json!({ "FSharp": merged }))`, built by `src/config.rs`.
- Init options refactored to use the same builder (flat shape preserved).
- [extension.toml](../extension.toml) schema key fixed:
  `fsac_custom_arguments` -> `fsac_custom_args`.
- README: canonical `settings.FSharp` example covering B1-B8 groups.
- Unit tests: (a) no settings -> defaults wrapped in `FSharp`; (b) user
  `settings.FSharp` overrides per key; (c) flat user fields tolerated;
  (d) bootstrap keys stripped; (e) nested `Fsac`/`InlayHints`/`CodeLenses`
  objects preserved verbatim including casing; (f) unknown future field
  passes through; (g) init output stays flat and unchanged in shape.

Gate: `cargo test`, `cargo check`, `cargo build --target wasm32-wasip2` pass;
manual smoke in Zed dev extension: set `"Linter": true` under
`settings.FSharp`, confirm FSAC behavior changes without restart (or, if Zed
only re-queries on restart, record that as the observed limit in the report).

### Phase 2 - C2 MSBuild language (S, declarative)

Deliverables: `languages/msbuild/config.toml` (`name = "MSBuild"`,
`grammar = "xml"`, `path_suffixes = ["props", "targets", "slnx"]`, same
comment/bracket settings as fsproj), plus `highlights.scm`, `indents.scm`,
`outline.scm` copied from `languages/fsproj/` (XML queries, language-agnostic).

Gate: TOML parses; copied `.scm` files hash-equal to the fsproj copies;
manual smoke: open a `.props`, `.targets`, `.slnx` file in the dev extension
and confirm language name `MSBuild` with XML highlighting. Risk noted:
`.props`/`.targets` also occur in C# projects; this is detection parity with
Zed's suffix model, not F#-only claiming.

### Phase 3 - C3 F# task templates (S, declarative)

Deliverables: `languages/fsharp/tasks.json` with templates using only
documented variables, in the existing fsproj file's style:

- `Run Current Script` - `dotnet fsi`, args `["$ZED_FILE"]` (for `.fsx`).
- `Build Project` - `dotnet build`, args `["$ZED_FILE"]` is invalid for `.fs`,
  so this task targets the worktree: args `["$ZED_WORKTREE_ROOT"]` is also
  wrong for multi-project roots; Phase 3 must pick and document: use
  `$ZED_RELATIVE_DIR`-relative project discovery is impossible in a static
  template, therefore ship `dotnet build` with no project arg and
  `cwd = "$ZED_DIRNAME"` documented as "builds the project containing the
  file's directory, if any". If that proves wrong in smoke, drop this task.
- `Test Project` - `dotnet test`, same cwd constraint as build.

Each task sets `tags` placeholders (`fsharp-script`, `fsharp-build`,
`fsharp-test`) so Phase 6 runnables can bind to them.

Gate: JSON parses as a task array; `task: spawn` in the dev extension lists
the templates for `.fsx` and `.fs` buffers; `Run Current Script` executes a
hello-world `.fsx`. Failure of the build/test cwd assumption is a gate
failure for those two tasks only, not for the script task.

### Phase 4 - C5 grammar sync script (M, automation)

Deliverables: `scripts/sync-tree-sitter-fsharp.ps1` with parameters
`-Tag` (default: latest `v*` tag from `git ls-remote`) and `-Check`, plus
the cross-platform `scripts/sync-tree-sitter-fsharp.fsx` (primary; run as
`dotnet fsi scripts/sync-tree-sitter-fsharp.fsx -- [--tag <vX.Y.Z>] [--check]`,
where `--` separates `dotnet fsi` options from script arguments). The `.ps1`
remains as a Windows convenience wrapper. The debug-config generator is
likewise available cross-platform as
`dotnet fsi scripts/generate-debug-config.fsx -- --root <dir>` (see README).

Behavior: resolve tag -> commit SHA; clone/fetch
`MangelMaxime/tree-sitter-fsharp` to a temp dir; copy
`queries/zed/*.scm` (7 files) to `languages/fsharp/` and
`queries/zed/signature/*.scm` (7 files) to `languages/fsharp-signature/`;
rewrite both `commit` values in [extension.toml](../extension.toml) to the
SHA; print a diff summary. `-Check` performs no writes and exits non-zero
when pins or any of the 14 files differ from the resolved tag. The script
never commits or pushes.

Gate: `-Check` passes on the current tree at `v0.3.0`; a scratch-copy run
with `-Tag v0.2.1` produces exactly the known 0.2.1 file set (spot-check
`highlights.scm` blob `36f7880` for signature) and `-Check` then fails,
proving both directions. `cargo check` unaffected.

### Phase 5 - A2 + A3 labels (M)

Deliverables: `label_for_completion` and `label_for_symbol` in
[src/lib.rs](../src/lib.rs), pure builders in `src/config.rs` or a new
`src/labels.rs`, unit tests with fabricated `Completion`/`Symbol` values.

Design constraints from hard facts: completion input may carry `detail`
and `label_details { detail, description }`; symbol input is only
`{ kind, name }`. Completion label format: displayed text =
`label` + literal suffix from detail when present and not already prefixed
by the label; `code` = displayed text; spans = code-range over the whole
text; `filter_range` = range of `label` within displayed text. Symbol
label: `code = name`, single code-range span, `filter_range = 0..name.len()`,
return `None` for kinds where this adds nothing (decide per kind in code,
default `None` unless formatting changes the text).

Gate: unit tests cover: no-detail completion returns `None`; detail present
produces suffix and correct filter range; detail equal to label returns
`None`; unicode label lengths are byte-correct in ranges; symbol `None`
cases. Manual smoke: F# completion list shows signature suffixes and
filtering by name still works in the dev extension.

### Phase 6 - C4 runnables (M-L, grammar-dependent)

Deliverables: `languages/fsharp/runnables.scm`, `tags` wiring to Phase 3
tasks, fixture `.fsx`/`.fs` samples in the phase report (not committed
unless useful as docs examples).

Spike first (gate before writing the query): pick targets that a static
task can actually run. Known-good: whole `.fsx` script
(`dotnet fsi $ZED_FILE`). Uncertain: `[<EntryPoint>]` functions and test
functions, because `dotnet run`/`dotnet test` need a project, which the
runnable context cannot discover. The query may capture a project-agnostic
name into `ZED_CUSTOM_*`, but the task still cannot resolve the `.fsproj`.
Spike output decides which targets ship; EntryPoint/test runnables ship
only if a task form is proven in smoke (e.g. `dotnet test` run from
`$ZED_DIRNAME` upward search is not available, so expect script-only).

Query facts: `@run` on the node at the binding, `(#set! tag fsharp-script)`
must match a `tags` entry from Phase 3. Node names must come from the
0.3.0 grammar (`let_binding` with `name:` field; attributes are
`attribute` nodes - verify exact node/field names against
`grammars/fsharp/src/node-types.json` in the pinned grammar before writing).

Gate: query compiles against the 0.3.0 grammar (upstream
`queries/zed` check method or tree-sitter CLI if available; otherwise
dev-extension load with no query errors in Zed log); run button appears
on the fixture script and executes it; no run buttons on plain `.fs`
library files.

### Phase 7 - A4 slash commands (spike, then S or defer)

Spike deliverable (no production code): minimal `[slash_commands.probe]`
plus `run_slash_command` returning fixed text, installed as dev extension
on Zed 1.31.0. Record one of: (a) command appears and runs in the agent
panel - proceed to implement one useful command
(`fsharp-project-info`: worktree root, detected `.sln`/`.fsproj` files via
`worktree.read_text_file`-adjacent APIs are not available for listing, so
scope is limited to reporting root path and `dotnet --version` style
facts the host allows); (b) command never appears - close A4 as deferred,
document the removal, recommend MCP (A5) as the successor, remove spike.

Gate: spike evidence (log/screenshot description) recorded in the phase
report; parent decides implement vs defer. No silent shipping of dead code.

## 5. Workflow organization

Model policy: children run on faster models via the `workflow-subagent`
agent type with low/medium effort; the parent (muse-wonder-1.0) never
implements, only designs, reviews diffs, runs gates, merges, and pushes.
Writer children run with worktree isolation; verifier children are
read-only and get the writer's diff plus the phase gate text.

Per-phase dispatch pattern (2 children + parent gate):

1. Implementer (isolated): makes the phase deliverables, runs the phase's
   automated gate commands, returns: changed files, exact command outputs,
   unresolved items. Schema: `complete, evidence[], unresolved[]`.
2. Verifier (fresh, read-only, adversarial): checks the diff against the
   phase gate and the hard facts in section 1; tries to falsify at least
   the phase's riskiest claim (named per phase below). Same schema.
3. Parent gate: PASS (merge + commit + push), REWORK (one follow-up
   dispatch for the surviving gap, same lineage, no re-scoping), or
   DEFER (record why in this file). A phase is never marked done on the
   implementer's word alone.

Waves (dependency-ordered; a wave starts only after the previous wave's
parent gate passes):

| Wave | Phases | Why grouped |
|---|---|---|
| 1 | 0, 1, 2, 3 | Cheap wins; 1 depends on 0, 2 and 3 are independent declarative |
| 2 | 4, 5 | Medium: script automation, then labels (both touch tooling/code) |
| 3 | 6, 7 | Uncertain: runnable spike, slash spike; either may shrink |

Riskiest claims for verifiers: Wave 1 - workspace payload shape
(`{"FSharp": ...}`) and bootstrap-key stripping; Phase 2 - suffix
collisions; Phase 3 - `cwd` assumption. Wave 2 - PowerShell script writes
nothing in `-Check`; label `filter_range` byte ranges. Wave 3 - runnable
task actually executes; slash command actually appears.

## 6. Global verification ladder (every phase)

1. `cargo test` (once Phase 0 lands; before that, note "no tests exist").
2. `cargo check` - must show no new warnings beyond the 2 known `fsac.rs` ones.
3. `cargo build --target wasm32-wasip2` for any Rust-touching phase.
4. TOML/JSON parse check for every touched manifest/task file.
5. Manual dev-extension smoke for anything user-visible (Zed log clean).
6. `git status` clean except intended files before the parent commits.

## 7. Open questions (resolve at the named gate, not before)

- B2: enable `Linter` by default (FSAC docs) or keep FSAC code default
  `false`? Decide at Phase 1 gate; changing it is a behavior change.
- Phase 1 smoke: does Zed re-query workspace configuration live, or only
  at server start? Observed result goes in the Phase 1 report either way.
- Phase 3: build/test task `cwd` semantics on multi-project worktrees.
- Phase 5: real FSAC `detail` strings - capture 3 sample completions from
  a live server before finalizing the label format.
- Phase 6: are test/EntryPoint runnables viable without project discovery?
- Phase 7: is A4 alive on Zed 1.31.0 at all?

## 7.1 Wave status

- Wave 1 (Phases 0-3): automated gates PASS (parent re-ran `cargo test`
  9/9 and TOML parse). Manual editor smokes still owed: Phase 1
  `settings.FSharp` live behavior, Phase 2 MSBuild detection, Phase 3
  task spawn/execution. Committed per phase pending those smokes.
- Wave 2 (Phases 4-5): Phase 4 PASS in both directions (parent re-ran
  `-Check`, exit 0). Phase 5 automated PASS (parent re-ran `cargo test`
  18/18); completion/symbol editor smoke still owed, including whether
  Zed re-queries labels after FSAC `completionItem/resolve`. User
  reported Wave 1 "seems to work, nothing crashed".
- Wave 3: Phase 7 CLOSED AS REMOVED - extension slash commands have no
  registration/invocation path on Zed 1.31.0 (dual-verified at the exact
  installed commit); A4 deferred, MCP (A5) is the successor. Phase 6
  reworked to the user's spec, superseding the script-only gate above:
  `.fsx`/`.fsscript` are now a separate `F# Script` language whose
  top-level lets run via `dotnet fsi`; `.fs` shows a run button only on
  `[<EntryPoint>]`, running `dotnet run` in the entry file's directory.
  Automated gate PASS (tree-sitter query proofs incl. no captures on
  plain/module/obsolete-attribute files); editor smoke still owed.

## 8. Definition of done (whole plan)

All waves gated PASS or explicitly DEFERRED in this file; B1-B8 documented
in README with working `settings.FSharp` examples; `cargo test`,
`cargo check`, and the wasm build pass on `main`; grammar `-Check` passes;
fork `main` pushed with one commit per phase.

