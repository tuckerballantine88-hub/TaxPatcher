using System.Diagnostics;
using System.IO;
using System.Text.Json;

namespace TaxPatcher.Desktop;

public sealed record CoreResult(int ExitCode, string StdOut, string StdErr)
{
    public bool Ok => ExitCode == 0;
}

/// <summary>
/// Runs the native core harness (<c>taxpatch.exe</c>) and reads its JSON output.
///
/// The interface holds no optimization logic of its own: everything it shows comes from the core,
/// which is also where policy enforcement lives. A missing core is reported, never simulated.
/// </summary>
public sealed class CoreClient
{
    public CoreClient()
    {
        ExecutablePath = Path.Combine(AppContext.BaseDirectory, "taxpatch.exe");
    }

    public string ExecutablePath { get; }

    public bool Available => File.Exists(ExecutablePath);

    public async Task<CoreResult> RunAsync(params string[] args)
    {
        if (!Available)
        {
            return new CoreResult(-1, string.Empty,
                $"taxpatch.exe was not found next to the application ({ExecutablePath}). Build the core with 'cargo build --release'.");
        }

        var start = new ProcessStartInfo
        {
            FileName = ExecutablePath,
            RedirectStandardOutput = true,
            RedirectStandardError = true,
            UseShellExecute = false,
            CreateNoWindow = true,
        };
        foreach (var argument in args)
        {
            start.ArgumentList.Add(argument);
        }

        using var process = Process.Start(start);
        if (process is null)
        {
            return new CoreResult(-1, string.Empty, "the core process could not be started");
        }

        var stdoutTask = process.StandardOutput.ReadToEndAsync();
        var stderrTask = process.StandardError.ReadToEndAsync();
        await process.WaitForExitAsync();
        return new CoreResult(process.ExitCode, await stdoutTask, await stderrTask);
    }

    public async Task<(JsonDocument? Json, string Error)> RunJsonAsync(params string[] args)
    {
        var result = await RunAsync(args);
        if (!result.Ok)
        {
            return (null, string.IsNullOrWhiteSpace(result.StdErr)
                ? $"core exited with code {result.ExitCode}"
                : result.StdErr.Trim());
        }

        try
        {
            return (JsonDocument.Parse(result.StdOut), string.Empty);
        }
        catch (JsonException e)
        {
            return (null, $"core returned invalid JSON: {e.Message}");
        }
    }
}
