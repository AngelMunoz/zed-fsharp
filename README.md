This is a basic extension for Zed to enable F# features.

It also adds the `F# Project File` language for `.fsproj` files, with syntax highlighting and `Restore Current Project` / `Build Current Project` tasks.

## Tasks and runnables

F# files are split by kind: `.fs` files use the `FSharp` language, while `.fsx` / `.fsscript` scripts use the separate `F# Script` language (same grammar and highlighting; `fsautocomplete` serves both).

- **Scripts (`.fsx` / `.fsscript`)** — a run button appears on each top-level `let` binding and runs the whole script with the `Run Current Script` task (`dotnet fsi $ZED_FILE`, tag `fsharp-script`).
- **Projects (`.fs`)** — a run button appears only on a `let` binding marked `[<EntryPoint>]` and runs the `Run Project` task (`dotnet run`, tag `fsharp-entrypoint`). `Run Project` runs with `cwd = $ZED_DIRNAME`, i.e. it runs the project in the entry file's directory — the standard `dotnet` layout where `Program.fs` sits beside its `.fsproj`. Plain library `.fs` files show no run button.
- The `FSharp` language also ships `Build Project` (`dotnet build`) and `Test Project` (`dotnet test`) task templates, both run from `$ZED_DIRNAME`.

## Installation

Inside your [plugin directory](https://zed.dev/docs/extensions/installing-extensions#installation-location), run:

```sh
git clone git@github.com:nathanjcollins/zed-fsharp.git installed/fsharp
```

You can update the plugin to a pre-release version in the Zed installed plugin tab.

## Configuration

Settings are defined in your Zed `settings.json` (or per project in `.zed/settings.json`):

Below are a list of recommended configuration settings for F# projects:

### `env` 

```jsonc
{
  "lsp": {
    "fsautocomplete": {
      "binary": {
        "env": {
          // EXPERIMENTAL: Parallel project reference resolution in FSharp.Compiler.Service
          "FCS_ParallelReferenceResolution": "true",
          // Server GC: better throughput for solution-wide analysis
          "DOTNET_GCServer": "1",
          // DATAS (.NET 8+): scales GC heaps with live data instead of one-per-core,
          // keeping server GC's memory footprint reasonable
          "DOTNET_GCDynamicAdaptationMode": "1"
        }
      }
    }
  }
}
```

### `initialization_options`

Allows you to pass additional initialization options to `fsautocomplete`.

Your options take precedence over the default initialization options.

Below is non exhaustive list of available initialization options, with their default values.

```jsonc
{
  "lsp": {
    "fsautocomplete": {
      "initialization_options": {
        "UnnecessaryParenthesesAnalyzer": true,
        "AddPrivateAccessModifier": true,
        "ExternalAutocomplete": false,
        "fsac": {
          "cachedTypeCheckCount": 200,
        },
        "UnusedOpensAnalyzer": true,
        "UnusedDeclarationsAnalyzer": true,
        "InterfaceStubGeneration": true,
        "AbstractClassStubGeneration": true,
        "UnionCaseStubGeneration": true,
        "RecordStubGeneration": true,
        "TooltipShowDocumentationLink": false,
        // etc.
      },
    }
  }
}
```

### `settings.FSharp` (canonical FSAC configuration)

This is the canonical location for FSAC configuration. The extension forwards these settings to `fsautocomplete` as workspace configuration (`{ "FSharp": { ... } }`), so FSAC merges them over its running config when they change. Your keys are forwarded verbatim and are never renamed — top-level fields are `PascalCase`, nested `InlayHints` fields are camelCase, exactly as FSAC expects.

`initialization_options` (above) are still supported and are applied by FSAC at startup; `settings.FSharp` values then merge over them. The extension's 10 default fields (e.g. `AutomaticWorkspaceInit: true`, the unused-open / unused-declaration analyzers, and the stub generators) apply underneath both, and your values win per key.

Bare FSAC fields placed directly under `settings` (without the `FSharp` wrapper) are also tolerated for backward compatibility, but `settings.FSharp` is the documented shape. The bootstrap keys `fsac_custom_path` and `fsac_custom_args` live directly under `settings` (see below) and are stripped before anything is forwarded to FSAC.

```jsonc
{
  "lsp": {
    "fsautocomplete": {
      "settings": {
        "FSharp": {
          // B1: Ionide analyzers
          "EnableAnalyzers": false,
          "AnalyzersPath": [],
          "IncludeAnalyzers": [],
          "ExcludeAnalyzers": [],
          // B2: Fantomas-based linter (FSAC default is false)
          "Linter": false,
          "LinterConfig": null,
          // B3: code lenses, inlay hints, pipeline hints
          "CodeLenses": {
            "Signature": { "Enabled": true },
            "References": { "Enabled": true }
          },
          "InlayHints": {
            "typeAnnotations": true,
            "parameterNames": true,
            "disableLongTooltip": true
          },
          "PipelineHints": { "Enabled": true, "Prefix": " // " },
          // B4: completion and name simplification
          "KeywordsAutocomplete": false,
          "ExternalAutocomplete": false,
          "FullNameExternalAutocomplete": false,
          "SimplifyNameAnalyzer": false,
          "ResolveNamespaces": false,
          // B5: stub generation bodies / identifiers
          "UnionCaseStubGenerationBody": "failwith \"Not Implemented\"",
          "RecordStubGenerationBody": "failwith \"Not Implemented\"",
          "InterfaceStubGenerationObjectIdentifier": "this",
          "InterfaceStubGenerationMethodBody": "failwith \"Not Implemented\"",
          "AbstractClassStubGenerationObjectIdentifier": "this",
          "AbstractClassStubGenerationMethodBody": "failwith \"Not Implemented\"",
          // B6: FSI and SDK (FSIExtraParameters is the deprecated combo option)
          "FSIExtraParameters": [],
          "FSIExtraInteractiveParameters": [],
          "FSIExtraSharedParameters": [],
          "FSICompilerToolLocations": [],
          "DotNetRoot": null,
          "UseSdkScripts": true,
          // B7: workspace loading
          "WorkspaceModePeekDeepLevel": 2,
          "ExcludeProjectDirectories": [],
          "DisableInMemoryProjectReferences": false,
          "GenerateBinlog": false,
          // B8: FSAC internals and display
          "Fsac": {
            "CachedTypeCheckCount": 200,
            "ParallelReferenceResolution": true
          },
          "EnableReferenceCodeLens": false,
          "IndentationSize": 4,
          "LineLens": { "Enabled": "never", "Prefix": " // " },
          "TooltipMode": "full",
          "Notifications": {
            "Trace": false,
            "TraceNamespaces": [],
            "BackgroundServiceProgress": false
          }
        }
      }
    }
  }
}
```

Unknown or future FSAC fields placed under `settings.FSharp` are passed through untouched, so newer FSAC options work without an extension update.

For example, to enable the linter without restarting the server, set:

```jsonc
{
  "lsp": {
    "fsautocomplete": {
      "settings": {
        "FSharp": {
          "Linter": true
        }
      }
    }
  }
}
```

### `fsac_custom_args`

Allows you to pass additional command-line arguments to `fsautocomplete`.

```jsonc
{
  "lsp": {
    "fsautocomplete": {
      "settings": {
        "fsac_custom_args": [
          // EXPERIMENTAL: Enable MSBuild Graph workspace loading. Should be faster than the default workspace loading
          "--project-graph-enabled",
          // EXPERIMENTAL: Use Transparent Compiler in FSharp.Compiler.Service. Should have better performance characteristics
          // See https://github.com/dotnet/fsharp/pull/15179 for more details
          "--use-fcs-transparent-compiler"
        ]
      }
    }
  }
}
```

The arguments above are the recommended configuration.

Run `fsautocomplete --help` to see all available arguments.

### `fsac_custom_path`

Allows you to use your own `fsautocomplete` instead of the one automatically downloaded by the extension. The path must point to `fsautocomplete.dll`, as it is run via `dotnet`.

```jsonc
{
  "lsp": {
    "fsautocomplete": {
      "settings": {
        "fsac_custom_path": "/absolute/path/to/fsautocomplete.dll"
      }
    }
  }
}
```

## Debugging

The extension ships a debug adapter based on [netcoredbg](https://github.com/Samsung/netcoredbg), which is downloaded automatically from its GitHub releases the first time you start a debug session.

### Debugging a `dotnet run` task (recommended)

Out of the box, F5 works without any configuration: open a file with an `[<EntryPoint>]` (or use any `dotnet run` task) and start the debugger (`debugger: start`) — the shipped `Run Project` task appears as a preconfigured scenario that runs `dotnet build`, resolves the built assembly automatically via MSBuild, and launches it under the debugger. No `debug.json` and no manually locating/picking a DLL. A custom `dotnet run` task in your `.zed/tasks.json` works the same way:

```jsonc
[
  {
    "label": "run my app",
    "command": "dotnet",
    // `--project` and arguments after `--` are supported
    "args": ["run", "--project", "src/MyApp"],
  }
]
```

then the task shows up in the debugger's new session modal (`debugger: start`) and can be debugged directly: the extension turns it into a `dotnet build` invocation, asks MSBuild for the built assembly path, and launches that assembly under the debugger. No `debug.json` and no hardcoded DLL path needed.

Note that the task must use `"command": "dotnet"` with the arguments in `"args"` (as above) to be recognized, and resolving the assembly path requires .NET SDK 8 or later. If the project targets multiple frameworks, add e.g. `--framework net9.0` to the task's args.

#### Which project gets launched, and RID / `RuntimeIdentifier`

F5 follows the file you start from, not a solution-wide guess: pressing F5 from a file with an `[<EntryPoint>]` runs that file's project (the `Run Project` task runs with `cwd = $ZED_DIRNAME`, and the locator asks that project for its built assembly). The extension never auto-selects a different executable project for you.

To debug for a specific runtime identifier (RID), either set `<RuntimeIdentifier>` in the executable project (it is honoured when MSBuild evaluates the build) or declare a task with the RID and debug that task:

```jsonc
[
  {
    "label": "run my app (win-arm64)",
    "command": "dotnet",
    "args": ["run", "-r", "win-arm64"]
  }
]
```

The `dotnet run -r <rid>` form is converted to `dotnet build -r <rid>`, and the locator forwards it to MSBuild as `-p:RuntimeIdentifier=<rid>` when resolving the built assembly path.

#### Starting from a library file

Libraries cannot be launched, so starting the debugger from a plain library `.fs` file (via a `dotnet run` task in the library's directory) fails with a clear error naming the project and its `OutputType` (e.g. `Library`) instead of trying to debug the library DLL. To debug through a library, either open the executable project's `[<EntryPoint>]` file and press F5 there, or declare it explicitly with a `dotnet run --project <exe>` task in `.zed/tasks.json` or a `.zed/debug.json` entry (below) pointing at the executable project.

#### Generate `.zed/debug.json` for a whole solution

To create launch entries for every executable project in a solution in one command, run the generator script from your solution root. The cross-platform F# script only needs `dotnet` (the `--` separates `dotnet fsi` options from script arguments):

```sh
dotnet fsi scripts/generate-debug-config.fsx -- --root <solution-directory>
```

On Windows, `pwsh scripts/generate-debug-config.ps1 -Root <solution-directory>` is an equivalent convenience wrapper.

It writes `<solution-directory>/.zed/debug.json` (use `--output <path>` to write elsewhere, and `--force` to overwrite an existing file — without `--force` it refuses to overwrite). Only `Exe`/`WinExe` projects get entries; libraries and test projects are skipped, and each entry's `program` is the project's built assembly path relative to the worktree root. Run `dotnet build` for the solution before launching one of the generated entries.

### Debugging with an explicit configuration

As a fallback (e.g. for a custom program path), create a `.zed/debug.json` in your project:

```jsonc
[
  {
    "label": "Debug F# app",
    "adapter": "netcoredbg",
    "request": "launch",
    // Path to the assembly produced by `dotnet build`
    "program": "$ZED_WORKTREE_ROOT/bin/Debug/net9.0/MyApp.dll",
    "cwd": "$ZED_WORKTREE_ROOT",
    "args": [],
    "env": {},
    "stopAtEntry": false
  }
]
```

Build your project first (`dotnet build`), or add a `build` step to the configuration so Zed builds before every session:

```jsonc
[
  {
    "label": "Debug F# app (with build)",
    "adapter": "netcoredbg",
    "request": "launch",
    "program": "$ZED_WORKTREE_ROOT/bin/Debug/net9.0/MyApp.dll",
    "build": {
      "command": "dotnet",
      "args": ["build"]
    }
  }
]
```

You can also attach to a running .NET process:

```jsonc
[
  {
    "label": "Attach to F# app",
    "adapter": "netcoredbg",
    "request": "attach",
    "processId": 12345
  }
]
```

Alternatively, launching via the new session modal (`debugger: start`) works without any configuration file.

To use your own netcoredbg build instead of the downloaded one (e.g. on platforms without official builds, such as macOS x64), point Zed at it in your `settings.json`:

```jsonc
{
  "dap": {
    "netcoredbg": {
      "binary": "/absolute/path/to/netcoredbg"
    }
  }
}
```

Feel free to contribute.
