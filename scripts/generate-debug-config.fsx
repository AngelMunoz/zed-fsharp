// Generates .zed/debug.json entries for every executable project in a solution.
// Cross-platform port of generate-debug-config.ps1 (requires only dotnet).
//
// Usage (the `--` separates `dotnet fsi` options from script arguments):
//   dotnet fsi scripts/generate-debug-config.fsx -- [--root <dir>] [--output <file>] [--force]
// Defaults: --root = current directory, --output = <root>/.zed/debug.json.
// Without --force an existing output file is not overwritten.
//
// Finds the solution under --root via `dotnet sln <root> list`, queries each
// project with MSBuild, and emits one netcoredbg launch entry per Exe/WinExe
// project. Library and test projects are excluded. Only the .NET BCL is used.

open System
open System.Diagnostics
open System.IO
open System.Text.Json

let fail (msg: string) : 'a =
    eprintfn "Error: %s" msg
    exit 1

let args = fsi.CommandLineArgs |> Array.skip 1 |> Array.toList

let mutable root = None
let mutable output = None
let mutable force = false

let rec parseArgs rest =
    match rest with
    | [] -> ()
    | "--root" :: value :: tail ->
        root <- Some value
        parseArgs tail
    | "--output" :: value :: tail ->
        output <- Some value
        parseArgs tail
    | "--root" :: [] -> fail "--root requires a value"
    | "--output" :: [] -> fail "--output requires a value"
    | "--force" :: tail ->
        force <- true
        parseArgs tail
    | ("-h" | "--help") :: _ ->
        printfn "Usage: dotnet fsi scripts/generate-debug-config.fsx -- [--root <dir>] [--output <file>] [--force]"
        exit 0
    | other :: _ -> fail (sprintf "Unknown argument: %s" other)

parseArgs args

let rootDir =
    let r = defaultArg root (Directory.GetCurrentDirectory())
    let full = Path.GetFullPath(r)
    if Directory.Exists full || File.Exists full then full
    else fail (sprintf "Root does not exist: %s" full)

let outputPath =
    match output with
    | Some o when Path.IsPathRooted o -> Path.GetFullPath o
    | Some o -> Path.GetFullPath(Path.Combine(rootDir, o))
    | None -> Path.Combine(rootDir, ".zed", "debug.json")

if File.Exists outputPath && not force then
    fail (sprintf "Refusing to overwrite existing file: %s (use --force to overwrite)" outputPath)

/// Run a process, capturing stdout+stderr. Returns (exitCode, combinedOutput).
let runCapture (fileName: string) (argv: string list) =
    let psi = ProcessStartInfo(fileName, RedirectStandardOutput = true, RedirectStandardError = true, UseShellExecute = false)
    argv |> List.iter (psi.ArgumentList.Add)
    use p = Process.Start psi
    let stdout = p.StandardOutput.ReadToEndAsync()
    let stderr = p.StandardError.ReadToEndAsync()
    p.WaitForExit()
    (p.ExitCode, stdout.Result + stderr.Result)

/// Path separators are normalized so the same logic works on Windows and Unix.
let splitSegments (path: string) =
    path.Split([| '/'; '\\' |], StringSplitOptions.RemoveEmptyEntries)

let isTestProject (projectPath: string) =
    let fileName = Path.GetFileName projectPath
    fileName.ToLowerInvariant().Contains(".test")
    || splitSegments projectPath
       |> Array.exists (fun s -> s.Equals("test", StringComparison.OrdinalIgnoreCase) || s.Equals("tests", StringComparison.OrdinalIgnoreCase))

let toForwardSlashes (path: string) =
    path.Replace(Path.DirectorySeparatorChar, '/').Replace(Path.AltDirectorySeparatorChar, '/')

let relativeForwardPath (baseDir: string) (path: string) =
    toForwardSlashes (Path.GetRelativePath(baseDir, Path.GetFullPath path))

// Find projects via the solution. --root may be a directory, a solution
// directory, or a solution file accepted by `dotnet sln`.
let slnExit, slnOutput = runCapture "dotnet" [ "sln"; rootDir; "list" ]
if slnExit <> 0 then
    fail (sprintf "Failed to list projects with 'dotnet sln %s list': %s" rootDir (slnOutput.Trim()))

let projects =
    let lines = slnOutput.Split([| "\r\n"; "\n" |], StringSplitOptions.None) |> Array.map (fun s -> s.Trim())
    let headerEnd = lines |> Array.tryFindIndex (fun s -> s.Length > 0 && s |> Seq.forall (fun c -> c = '-'))
    match headerEnd with
    | Some i -> lines[i + 1..] |> Array.filter (String.IsNullOrWhiteSpace >> not) |> Array.toList
    | None -> []

if List.isEmpty projects then
    fail (sprintf "No projects found by 'dotnet sln %s list'." rootDir)

// Directory that listed (relative) project paths are resolved against.
let slnBase = if File.Exists rootDir then Path.GetDirectoryName rootDir else rootDir

let entries = ResizeArray<JsonElement>()
let skipped = ResizeArray<string>()

for project in projects do
    let projectPath =
        if Path.IsPathRooted project then project else Path.GetFullPath(Path.Combine(slnBase, project))

    if isTestProject projectPath then
        skipped.Add(sprintf "%s (test project)" projectPath)
    else
        let msbExit, raw =
            runCapture "dotnet" [ "msbuild"; projectPath; "-getProperty:OutputType,TargetPath,AssemblyName,TargetFramework" ]

        if msbExit <> 0 then
            eprintfn "Warning: Skipping %s : dotnet msbuild failed: %s" projectPath (raw.Trim())
            skipped.Add(sprintf "%s (msbuild failed)" projectPath)
        else
            let mutable props : JsonElement option = None
            try
                let trimmed = raw.Trim()
                // Tolerate any log prefix: parse the outermost JSON object.
                let jsonText =
                    let start = trimmed.IndexOf '{'
                    let finish = trimmed.LastIndexOf '}'
                    if start >= 0 && finish > start then trimmed.Substring(start, finish - start + 1) else trimmed
                use doc = JsonDocument.Parse jsonText
                props <- Some (doc.RootElement.GetProperty("Properties").Clone())
            with ex ->
                eprintfn "Warning: Skipping %s : could not parse MSBuild JSON output: %s" projectPath ex.Message
                skipped.Add(sprintf "%s (unparseable msbuild output)" projectPath)

            match props with
            | None -> ()
            | Some p ->
                let get (name: string) =
                    match p.TryGetProperty name with
                    | true, v when v.ValueKind = JsonValueKind.String -> v.GetString().Trim()
                    | true, v -> v.ToString().Trim()
                    | _ -> ""

                let outputType = get "OutputType"
                if not (outputType.Equals("Exe", StringComparison.OrdinalIgnoreCase) || outputType.Equals("WinExe", StringComparison.OrdinalIgnoreCase)) then
                    skipped.Add(sprintf "%s (OutputType '%s')" projectPath outputType)
                else
                    let targetPath = get "TargetPath"
                    if String.IsNullOrWhiteSpace targetPath then
                        eprintfn "Warning: Skipping %s : MSBuild reported no TargetPath" projectPath
                        skipped.Add(sprintf "%s (no TargetPath)" projectPath)
                    else
                        // Label by project name, not AssemblyName: several heads (Windows/Linux/
                        // Mac) commonly share one AssemblyName and must stay distinguishable.
                        let label = Path.GetFileNameWithoutExtension projectPath
                        let relativeProgram = relativeForwardPath rootDir targetPath

                        let entryJson =
                            sprintf
                                """{"label": %s, "adapter": "netcoredbg", "request": "launch", "program": %s, "cwd": "$ZED_WORKTREE_ROOT", "args": [], "env": {}, "stopAtEntry": false}"""
                                (JsonSerializer.Serialize label)
                                (JsonSerializer.Serialize ("$ZED_WORKTREE_ROOT/" + relativeProgram))
                        entries.Add(JsonDocument.Parse(entryJson).RootElement.Clone())

let outputDir = Path.GetDirectoryName outputPath
if not (String.IsNullOrEmpty outputDir) && not (Directory.Exists outputDir) then
    Directory.CreateDirectory outputDir |> ignore

// Re-check at write time in case the file appeared while querying MSBuild.
if File.Exists outputPath && not force then
    fail (sprintf "Refusing to overwrite existing file: %s (use --force to overwrite)" outputPath)

let jsonText =
    use ms = new MemoryStream()
    use writer = new Utf8JsonWriter(ms, JsonWriterOptions(Indented = true))
    writer.WriteStartArray()
    for e in entries do e.WriteTo writer
    writer.WriteEndArray()
    writer.Flush()
    Text.Encoding.UTF8.GetString(ms.ToArray()) + Environment.NewLine

File.WriteAllText(outputPath, jsonText, Text.UTF8Encoding(false))

printfn "Wrote %d debug %s to %s" entries.Count (if entries.Count = 1 then "entry" else "entries") outputPath
for e in entries do
    printfn "  - %s: %s" (e.GetProperty("label").GetString()) (e.GetProperty("program").GetString())
if skipped.Count > 0 then
    printfn "Skipped %d project(s):" skipped.Count
    for item in skipped do printfn "  - %s" item
