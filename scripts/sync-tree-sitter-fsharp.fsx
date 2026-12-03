// Sync Zed query files and grammar pins from MangelMaxime/tree-sitter-fsharp.
// Cross-platform port of sync-tree-sitter-fsharp.ps1 (requires only dotnet + git).
//
// Usage (the `--` separates `dotnet fsi` options from script arguments):
//   dotnet fsi scripts/sync-tree-sitter-fsharp.fsx -- [--tag <vX.Y.Z>] [--check]
// Default --tag: latest v* tag from `git ls-remote`.
// --check writes nothing and exits non-zero on any difference.
// Never commits or pushes. Only the .NET BCL is used.
//
// Repo root resolution: this script lives in <repo-root>/scripts/, so the repo
// root is the parent of the script's own directory (__SOURCE_DIRECTORY__),
// independent of the current working directory.

open System
open System.Diagnostics
open System.IO
open System.Security.Cryptography
open System.Text.RegularExpressions

let upstream = "https://github.com/MangelMaxime/tree-sitter-fsharp.git"
let repoRoot = Path.GetFullPath(Path.Combine(__SOURCE_DIRECTORY__, ".."))
let extensionToml = Path.Combine(repoRoot, "extension.toml")

let fail (msg: string) : 'a =
    eprintfn "Error: %s" msg
    exit 1

let mutable tag : string option = None
let mutable check = false

let rec parseArgs rest =
    match rest with
    | [] -> ()
    | "--tag" :: value :: tail ->
        tag <- Some value
        parseArgs tail
    | "--tag" :: [] -> fail "--tag requires a value"
    | "--check" :: tail ->
        check <- true
        parseArgs tail
    | ("-h" | "--help") :: _ ->
        printfn "Usage: dotnet fsi scripts/sync-tree-sitter-fsharp.fsx -- [--tag <vX.Y.Z>] [--check]"
        exit 0
    | other :: _ -> fail (sprintf "Unknown argument: %s" other)

parseArgs (fsi.CommandLineArgs |> Array.skip 1 |> Array.toList)

let runGit (argv: string list) : string list =
    let psi = ProcessStartInfo("git", RedirectStandardOutput = true, RedirectStandardError = true, UseShellExecute = false)
    argv |> List.iter (psi.ArgumentList.Add)
    use p = Process.Start psi
    let stdout = p.StandardOutput.ReadToEndAsync()
    let stderr = p.StandardError.ReadToEndAsync()
    p.WaitForExit()
    let out = stdout.Result + stderr.Result
    if p.ExitCode <> 0 then
        fail (sprintf "git %s failed (exit %d): %s" (String.concat " " argv) p.ExitCode (out.Trim()))
    out.Split([| "\r\n"; "\n" |], StringSplitOptions.None) |> Array.toList

let sha256Normalized (path: string) : string option =
    // Normalize CRLF->LF so a Windows autocrlf checkout compares equal to upstream LF blobs.
    if not (File.Exists path) then None
    else
        let bytes = File.ReadAllBytes path
        use ms = new MemoryStream()
        let mutable i = 0
        while i < bytes.Length do
            if not (bytes[i] = 13uy && i + 1 < bytes.Length && bytes[i + 1] = 10uy) then
                ms.WriteByte bytes[i]
            i <- i + 1
        use sha = SHA256.Create()
        Some (Convert.ToHexString(sha.ComputeHash(ms.ToArray())))

let deleteTree (dir: string) =
    if Directory.Exists dir then
        try
            // Cloned git objects can be read-only; clear attributes first.
            for f in Directory.EnumerateFiles(dir, "*", SearchOption.AllDirectories) do
                try File.SetAttributes(f, FileAttributes.Normal) with _ -> ()
            Directory.Delete(dir, true)
        with _ -> ()

// --- Resolve tag ---
let resolvedTag =
    match tag with
    | Some t when not (String.IsNullOrWhiteSpace t) -> t
    | _ ->
        let lines = runGit [ "ls-remote"; "--tags"; "--refs"; upstream ]
        let tags =
            lines
            |> List.choose (fun line ->
                let m = Regex.Match(line, @"refs/tags/(v.+)$")
                if m.Success then Some m.Groups[1].Value else None)
        if List.isEmpty tags then
            fail (sprintf "No v* tags found at %s" upstream)
        let versionOf (t: string) =
            match Version.TryParse(t.TrimStart('v')) with
            | true, v -> v
            | _ -> Version("0.0")
        let latest = tags |> List.maxBy versionOf
        printfn "Resolved latest tag: %s" latest
        latest

// --- Resolve tag -> commit SHA (prefer peeled annotated tag) ---
let remoteLines = runGit [ "ls-remote"; upstream; sprintf "refs/tags/%s" resolvedTag; sprintf "refs/tags/%s^{}" resolvedTag ]
let parseSha (line: string) =
    let m = Regex.Match(line, @"^([0-9a-f]{40})\s+")
    if m.Success then Some m.Groups[1].Value else None

let resolvedSha =
    remoteLines
    |> List.filter (fun l -> l.TrimEnd().EndsWith("^{}"))
    |> List.tryPick parseSha
    |> Option.orElseWith (fun () -> remoteLines |> List.tryPick parseSha)
    |> Option.defaultWith (fun () -> fail (sprintf "Could not resolve tag '%s' at %s" resolvedTag upstream))

printfn "Tag %s -> commit %s" resolvedTag resolvedSha

// --- Fetch upstream to temp dir ---
let tmp = Path.Combine(Path.GetTempPath(), "tree-sitter-fsharp-" + Guid.NewGuid().ToString("N"))
let changed = ResizeArray<string>()
let diffs = ResizeArray<string>()
let mutable effectiveSha = resolvedSha

try
    runGit [ "-c"; "core.autocrlf=false"; "-c"; "core.eol=lf"; "clone"; "--quiet"; "--depth"; "1"; "--branch"; resolvedTag; upstream; tmp ] |> ignore
    let head = (runGit [ "-C"; tmp; "rev-parse"; "HEAD" ]).Head.Trim()
    if head <> effectiveSha then effectiveSha <- head

    let mappings =
        [ (Path.Combine(tmp, "queries", "zed"), Path.Combine(repoRoot, "languages", "fsharp"))
          (Path.Combine(tmp, "queries", "zed", "signature"), Path.Combine(repoRoot, "languages", "fsharp-signature")) ]

    let pairs = ResizeArray<string * string * string>()
    for (src, dst) in mappings do
        if not (Directory.Exists src) then
            fail (sprintf "Missing upstream dir: %s" src)
        let files = Directory.GetFiles(src, "*.scm") |> Array.sortBy Path.GetFileName
        if files.Length <> 7 then
            fail (sprintf "Expected 7 .scm files in %s, found %d" src files.Length)
        for f in files do
            pairs.Add((f, Path.Combine(dst, Path.GetFileName f), Path.GetFileName f))
    if pairs.Count <> 14 then
        fail (sprintf "Expected 14 query files, found %d" pairs.Count)

    // Current pins
    let tomlText = File.ReadAllText extensionToml
    let pins = Collections.Generic.Dictionary<string, string>()
    let mutable section : string option = None
    for line in Regex.Split(tomlText, "\r?\n") do
        let sec = Regex.Match(line, @"^\s*\[grammars\.(fsharp|fsharp_signature)\]\s*$")
        if sec.Success then section <- Some sec.Groups[1].Value
        elif Regex.IsMatch(line, @"^\s*\[") then section <- None
        elif Option.isSome section then
            let c = Regex.Match(line, @"commit\s*=\s*""([^""]+)""")
            if c.Success then pins[section.Value] <- c.Groups[1].Value

    for k in [ "fsharp"; "fsharp_signature" ] do
        let current = match pins.TryGetValue k with true, v -> v | _ -> null
        if current <> effectiveSha then
            diffs.Add(sprintf "pin [grammars.%s]: %s -> %s" k (if isNull current then "<none>" else current) effectiveSha)

    for (srcFile, dstFile, _name) in pairs do
        if sha256Normalized srcFile <> sha256Normalized dstFile then
            let rel = Path.GetRelativePath(repoRoot, dstFile).Replace('\\', '/')
            diffs.Add(sprintf "file differs: %s" rel)
            if not check then
                let dstDir = Path.GetDirectoryName dstFile
                if not (Directory.Exists dstDir) then Directory.CreateDirectory dstDir |> ignore
                File.Copy(srcFile, dstFile, true)
                changed.Add rel

    let pinFsharp = match pins.TryGetValue "fsharp" with true, v -> v | _ -> null
    let pinSig = match pins.TryGetValue "fsharp_signature" with true, v -> v | _ -> null
    if not check && (pinFsharp <> effectiveSha || pinSig <> effectiveSha) then
        let outLines = ResizeArray<string>()
        let mutable sec2 : string option = None
        for line in Regex.Split(tomlText, "\r?\n") do
            let sec = Regex.Match(line, @"^\s*\[grammars\.(fsharp|fsharp_signature)\]\s*$")
            if sec.Success then sec2 <- Some sec.Groups[1].Value
            elif Regex.IsMatch(line, @"^\s*\[") then sec2 <- None
            let newLine =
                if Option.isSome sec2 && Regex.IsMatch(line, @"commit\s*=") then
                    Regex.Replace(line, @"commit\s*=\s*""[^""]+""", sprintf "commit = \"%s\"" effectiveSha)
                else line
            outLines.Add newLine
        let newText = (String.Join("\n", outLines)).TrimEnd('\r', '\n') + "\n"
        File.WriteAllText(extensionToml, newText, Text.UTF8Encoding(false))
        changed.Add "extension.toml"
    ()
finally
    deleteTree tmp

// --- Report ---
if check then
    if diffs.Count = 0 then
        printfn "CHECK PASS: pins and all 14 query files match %s (%s)" resolvedTag effectiveSha
        exit 0
    else
        printfn "CHECK FAIL: %d difference(s) vs %s (%s):" diffs.Count resolvedTag effectiveSha
        for d in diffs do printfn "  %s" d
        exit 1
else
    if changed.Count = 0 && diffs.Count = 0 then
        printfn "Already in sync with %s (%s): no changes." resolvedTag effectiveSha
    else
        printfn "Synced to %s (%s). Changed %d item(s):" resolvedTag effectiveSha changed.Count
        for c in changed do printfn "  %s" c
        if diffs.Count > 0 then
            printfn "Diff summary:"
            for d in diffs do printfn "  %s" d
    exit 0
