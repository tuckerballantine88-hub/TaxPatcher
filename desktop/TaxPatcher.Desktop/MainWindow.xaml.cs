using System.Collections.ObjectModel;
using System.Diagnostics;
using System.IO;
using System.Text.Json;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using Microsoft.Win32;

namespace TaxPatcher.Desktop;

public sealed class GameRow
{
    public string Title { get; init; } = string.Empty;
    public string Store { get; init; } = string.Empty;
    public string Build { get; init; } = string.Empty;
    public string CompatLabel { get; init; } = string.Empty;
    public string CompatId { get; init; } = string.Empty;
    public string Manifest { get; init; } = string.Empty;
    public string Slug { get; init; } = string.Empty;
}

public sealed class PlanRow
{
    public bool IsApproved { get; set; }
    public string Setting { get; init; } = string.Empty;
    public string SettingId { get; init; } = string.Empty;
    public string Before { get; init; } = string.Empty;
    public string After { get; init; } = string.Empty;
    public string Reason { get; init; } = string.Empty;
}

public sealed class VaultRow
{
    public string Id { get; init; } = string.Empty;
    public string Label { get; init; } = string.Empty;
    public string State { get; init; } = string.Empty;
    public string Steps { get; init; } = string.Empty;
}

public sealed class CheckRow
{
    public string Name { get; init; } = string.Empty;
    public string Observed { get; init; } = string.Empty;
    public string Required { get; init; } = string.Empty;
    public bool Passed { get; init; }
    public Brush Colour => Passed ? (Brush)Application.Current.Resources["SuccessBrush"]
                                 : (Brush)Application.Current.Resources["ErrorBrush"];
}

public partial class MainWindow : Window
{
    private readonly CoreClient _core = new();
    private readonly ObservableCollection<PlanRow> _plan = new();
    private string? _planDigest;
    private string? _planGameId;
    private string? _planBuild;
    private string _planJson = string.Empty;
    private string _capturePath = string.Empty;

    private static readonly string[] Titles =
    {
        "Dashboard", "Game Library", "Optimizer", "TaxScale", "Benchmarks", "Patch Vault", "TaxLab", "Settings",
    };

    private static readonly string[] Subtitles =
    {
        "What this computer is, and what TaxPatcher can establish about it.",
        "Games found through local launcher manifests, and their compatibility classification.",
        "Proposals with their reasons. Nothing is applied without the exact digest and your approval.",
        "Upscaling and frame technologies. This build reports what is and is not implemented.",
        "Frame-time statistics from your own captures, with explicit provenance.",
        "Verified backups, journals, and conflict-aware restoration.",
        "Experimental research, kept separate and disabled.",
        "Local data, interface behaviour and privilege model.",
    };

    public MainWindow()
    {
        InitializeComponent();
        PlanGrid.ItemsSource = _plan;
        ReducedMotionCheck.IsChecked = App.ReducedMotion;
        DataPathText.Text = DataDirectory;
        CoreStatus.Text = _core.Available ? "Core: connected" : "Core: taxpatch.exe not found";

        Loaded += async (_, _) =>
        {
            await ScanAsync();
            await RefreshVaultAsync();
        };
    }

    private static string DataDirectory
    {
        get
        {
            var overridden = Environment.GetEnvironmentVariable("TAXPATCHER_DATA");
            if (!string.IsNullOrEmpty(overridden))
            {
                return overridden;
            }
            var local = Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData);
            return Path.Combine(local, "TaxPatcher");
        }
    }

    // ---------------------------------------------------------------- navigation

    private void Nav_Click(object sender, RoutedEventArgs e)
    {
        if (sender is Button button && int.TryParse(button.Tag?.ToString(), out var index))
        {
            ShowPanel(index);
        }
    }

    private void ShowPanel(int index)
    {
        var panels = new[]
        {
            PanelDashboard, PanelLibrary, PanelOptimizer, PanelTaxScale,
            PanelBenchmarks, PanelVault, PanelLab, PanelSettings,
        };
        var buttons = new[]
        {
            NavDashboard, NavLibrary, NavOptimizer, NavTaxScale,
            NavBenchmarks, NavVault, NavLab, NavSettings,
        };
        if (index < 0 || index >= panels.Length)
        {
            return;
        }

        for (var i = 0; i < panels.Length; i++)
        {
            panels[i].Visibility = i == index ? Visibility.Visible : Visibility.Collapsed;
            buttons[i].Style = (Style)Application.Current.Resources[i == index ? "NavButtonActive" : "NavButton"];
        }
        ViewTitle.Text = Titles[index];
        ViewSubtitle.Text = Subtitles[index];
    }

    protected override void OnPreviewKeyDown(System.Windows.Input.KeyEventArgs e)
    {
        if (e.Key >= System.Windows.Input.Key.D1 && e.Key <= System.Windows.Input.Key.D8 &&
            (System.Windows.Input.Keyboard.Modifiers & System.Windows.Input.ModifierKeys.Control) != 0)
        {
            ShowPanel((int)e.Key - (int)System.Windows.Input.Key.D1);
            e.Handled = true;
        }
        base.OnPreviewKeyDown(e);
    }

    // ---------------------------------------------------------------- dashboard

    private void Rescan_Click(object sender, RoutedEventArgs e) => _ = ScanAsync();

    private async Task ScanAsync()
    {
        HwWarnings.Text = "Reading hardware…";
        var (json, error) = await _core.RunJsonAsync("scan");
        if (json is null)
        {
            HwWarnings.Text = error;
            CoreStatus.Text = "Core: unavailable";
            return;
        }

        using (json)
        {
            var root = json.RootElement;
            var hw = root.GetProperty("hardware");
            HwOs.Text = $"{Text(hw, "os_name")} ({Text(hw, "os_build")}) · {Text(hw, "arch")}";
            HwCpu.Text = $"{Text(hw, "cpu_name")} · {Number(hw, "logical_cores")} logical / {Number(hw, "physical_cores")} physical";
            var gpus = hw.TryGetProperty("gpus", out var list) && list.GetArrayLength() > 0
                ? string.Join(" + ", list.EnumerateArray().Select(g =>
                    $"{Text(g, "name")} ({Number(g, "dedicated_vram_mb")} MB dedicated, {(g.TryGetProperty("integrated", out var i) && i.GetBoolean() ? "integrated" : "discrete")})"))
                : "no supported adapter reported";
            HwGpu.Text = gpus;
            HwRam.Text = $"{Number(hw, "system_ram_mb")} MB";
            var display = hw.TryGetProperty("display", out var d) && d.ValueKind == JsonValueKind.Object
                ? $"{Number(d, "width")} × {Number(d, "height")} (refresh not established)"
                : "not established";
            HwDisplay.Text = display;
            HwClass.Text = Text(hw, "device_class").Replace('_', ' ');
            HwPower.Text = $"{Text(hw, "power_source")}{(hw.TryGetProperty("battery_percent", out var b) && b.ValueKind == JsonValueKind.Number ? $" · {b.GetInt32()}%" : string.Empty)}";
            HwSensors.Text = hw.TryGetProperty("sensors", out var s) && s.GetArrayLength() > 0
                ? string.Join(", ", s.EnumerateArray().Select(v => v.ToString()))
                : "no supported temperature, power or utilisation interface";

            var provenance = new ObservableCollection<string>(
                root.GetProperty("methods").EnumerateArray().Select(v => "· " + v.GetString()));
            HwProvenance.ItemsSource = provenance;

            var warnings = root.GetProperty("warnings").EnumerateArray().Select(v => v.GetString()).ToArray();
            HwWarnings.Text = warnings.Length == 0 ? "No warnings." : string.Join("\n", warnings);
            HwAssessment.Text = "Detection records only what the platform exposes. Open the Optimizer to see what follows for a specific game.";
        }
    }

    // ---------------------------------------------------------------- library

    private void DiscoverGames_Click(object sender, RoutedEventArgs e) => _ = DiscoverAsync();

    private async Task DiscoverAsync()
    {
        LibraryNote.Text = "Reading local launcher manifests…";
        var (json, error) = await _core.RunJsonAsync("games");
        if (json is null)
        {
            LibraryNote.Text = error;
            return;
        }

        using (json)
        {
            var rows = json.RootElement.GetProperty("games").EnumerateArray()
                .Select(g => new GameRow
                {
                    Title = Text(g, "title"),
                    Store = Text(g, "store"),
                    Build = Text(g, "build"),
                    Slug = Text(g, "slug"),
                    Manifest = Text(g, "manifest"),
                    CompatId = g.TryGetProperty("compat_id", out var id) && id.ValueKind == JsonValueKind.String ? id.GetString() ?? string.Empty : string.Empty,
                    CompatLabel = g.TryGetProperty("compat_id", out var id2) && id2.ValueKind == JsonValueKind.String ? "recorded" : "no record",
                })
                .ToArray();
            GamesGrid.ItemsSource = rows;

            var warnings = json.RootElement.GetProperty("warnings").EnumerateArray().Select(v => v.GetString()).ToArray();
            var sources = json.RootElement.GetProperty("sources").EnumerateArray().Select(v => v.GetString()).ToArray();
            LibraryNote.Text = rows.Length == 0
                ? "No games discovered from the implemented storefronts. " + string.Join(" ", warnings)
                : $"{rows.Length} game(s) from {sources.Length} source(s). " + string.Join(" ", warnings);
        }
    }

    private void GamesGrid_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (GamesGrid.SelectedItem is not GameRow row)
        {
            return;
        }
        OptGameId.Text = string.IsNullOrEmpty(row.CompatId) ? row.Slug : row.CompatId;
        OptBuild.Text = row.Build;
        SelectedGameDetail.Text =
            $"{row.Title} · {row.Store} · build {row.Build}\n" +
            $"Compatibility identifier: {(string.IsNullOrEmpty(row.CompatId) ? "none (add a reviewed record or use generic guidance)" : row.CompatId)}\n" +
            $"Manifest: {row.Manifest}";
    }

    // ---------------------------------------------------------------- optimizer

    private void GeneratePlan_Click(object sender, RoutedEventArgs e) => _ = GeneratePlanAsync();

    private async Task GeneratePlanAsync()
    {
        var preset = OptPreset.SelectedItem is ComboBoxItem item
            ? (item.Content?.ToString() ?? "balanced").ToLowerInvariant().Replace(' ', '-')
            : "balanced";
        if (preset == "advanced-custom")
        {
            preset = "advanced";
        }
        var target = OptTarget.Text.Trim();
        var gameId = OptGameId.Text.Trim();
        if (gameId.Length == 0)
        {
            OptMessage.Text = "Enter a compatibility identifier, or select a game in the Library.";
            return;
        }

        _plan.Clear();
        _planDigest = null;
        OptDigest.Text = string.Empty;
        OptOutput.Text = string.Empty;
        OptMessage.Text = "Building a plan…";

        string[] args = { "plan", gameId, "--preset", preset, "--target", target, "--pretty" };
        if (!string.IsNullOrWhiteSpace(OptBuild.Text))
        {
            args = args.Concat(new[] { "--build", OptBuild.Text.Trim() }).ToArray();
        }

        var (json, error) = await _core.RunJsonAsync(args);
        if (json is null)
        {
            OptMessage.Text = error;
            return;
        }

        using (json)
        {
            var root = json.RootElement;
            _planDigest = Text(root, "plan_digest");
            _planGameId = Text(root, "game_id");
            _planBuild = Text(root, "build");
            // Keep the exact document the core produced: `apply` re-hashes it and refuses any
            // plan whose digest differs from the one the user approved.
            _planJson = root.GetRawText();
            OptDigest.Text = $"Plan digest: {_planDigest}";

            var assessment = root.GetProperty("assessment");
            var reasons = assessment.GetProperty("reasons").EnumerateArray().Select(v => v.GetString()).ToArray();
            OptMessage.Text = assessment.GetProperty("hard_blockers").GetArrayLength() > 0
                ? "A declared hardware requirement is unmet: " + string.Join("; ", assessment.GetProperty("hard_blockers").EnumerateArray().Select(v => v.GetString()))
                : $"Leading limit: {Text(assessment, "primary")} (confidence {assessment.GetProperty("confidence").GetDouble():0.00}). " + string.Join(" ", reasons);

            foreach (var change in root.GetProperty("changes").EnumerateArray())
            {
                _plan.Add(new PlanRow
                {
                    IsApproved = false,
                    Setting = Text(change, "label"),
                    SettingId = Text(change, "setting_id"),
                    Before = change.TryGetProperty("before", out var before) && before.ValueKind == JsonValueKind.Object ? ValueLabel(before) : "read when applying",
                    After = ValueLabel(change.GetProperty("after")),
                    Reason = Text(change, "reason"),
                });
            }

            if (_plan.Count == 0)
            {
                OptMessage.Text += " No automatic change is proposed for this preset; Advanced Custom leaves the controls to you.";
            }
            foreach (var note in root.GetProperty("notes").EnumerateArray())
            {
                OptOutput.Text += note.GetString() + Environment.NewLine;
            }
        }
    }

    private void SelectAllPlan_Click(object sender, RoutedEventArgs e)
    {
        foreach (var row in _plan)
        {
            row.IsApproved = true;
        }
        PlanGrid.Items.Refresh();
    }

    private async void ApplyPlan_Click(object sender, RoutedEventArgs e)
    {
        if (_plan.Count == 0 || string.IsNullOrEmpty(_planDigest) || _planGameId is null || _planBuild is null)
        {
            OptOutput.Text = "Generate a plan first.";
            return;
        }
        if (_plan.Any(r => !r.IsApproved))
        {
            OptOutput.Text = "Every proposal must be approved explicitly before this build will apply the plan.";
            return;
        }

        var folder = new OpenFolderDialog { Title = "Select the game's installation folder" };
        if (folder.ShowDialog(this) != true)
        {
            return;
        }

        var confirm = MessageBox.Show(
            $"Apply {_plan.Count} approved change(s) to {_planGameId} build {_planBuild}?\n\n" +
            "A verified backup and a transaction journal entry are created first.",
            "Apply optimization plan", MessageBoxButton.OKCancel, MessageBoxImage.Question);
        if (confirm != MessageBoxResult.OK)
        {
            return;
        }

        var planFile = Path.Combine(Path.GetTempPath(), "taxpatcher-plan.json");
        try
        {
            File.WriteAllText(planFile, _planJson);
            var (json, error) = await _core.RunJsonAsync(
                "apply", planFile, "--approve", _planDigest, "--game-dir", folder.FolderName);
            if (json is null)
            {
                OptOutput.Text = error;
                return;
            }
            using (json)
            {
                OptOutput.Text = json.RootElement.ToString();
            }
        }
        finally
        {
            if (File.Exists(planFile))
            {
                File.Delete(planFile);
            }
        }
        await RefreshVaultAsync();
    }

    // ---------------------------------------------------------------- benchmarks

    private void ChooseCapture_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new OpenFileDialog
        {
            Title = "Choose a frame-time capture",
            Filter = "PresentMon CSV (*.csv)|*.csv|Frame intervals (*.json)|*.json|All files (*.*)|*.*",
        };
        if (dialog.ShowDialog(this) == true)
        {
            _capturePath = dialog.FileName;
            BenchFile.Text = _capturePath;
        }
    }

    private void Summarise_Click(object sender, RoutedEventArgs e) => _ = SummariseAsync();

    private async Task SummariseAsync()
    {
        if (string.IsNullOrEmpty(_capturePath))
        {
            BenchSummary.Text = "Choose a capture first.";
            return;
        }
        BenchSummary.Text = "Calculating…";
        BenchChecks.ItemsSource = null;

        var (json, error) = await _core.RunJsonAsync("bench", "summarise", "--frames", _capturePath, "--target", BenchTarget.Text.Trim());
        if (json is null)
        {
            BenchSummary.Text = error;
            return;
        }
        using (json)
        {
            var summary = json.RootElement.GetProperty("summary");
            var verdict = json.RootElement.GetProperty("verdict");
            BenchSummary.Text =
                $"Provenance: {Text(json.RootElement, "provenance")}\n" +
                $"Average {summary.GetProperty("average_fps").GetDouble():0.0} FPS · 1% low {summary.GetProperty("low_1pct_fps").GetDouble():0.0} FPS · 0.1% low {summary.GetProperty("low_0_1pct_fps").GetDouble():0.0} FPS\n" +
                $"Median {summary.GetProperty("median_ms").GetDouble():0.00} ms · p99 {summary.GetProperty("p99_ms").GetDouble():0.00} ms · max {summary.GetProperty("max_ms").GetDouble():0.00} ms · {summary.GetProperty("frames").GetInt64()} intervals\n" +
                $"Gate: {(verdict.GetProperty("passed").GetBoolean() ? "met" : "not met")} against {verdict.GetProperty("target_fps").GetInt64()} FPS";

            BenchChecks.ItemsSource = verdict.GetProperty("checks").EnumerateArray()
                .Select(c => new CheckRow
                {
                    Name = Text(c, "name"),
                    Observed = Text(c, "observed"),
                    Required = Text(c, "required"),
                    Passed = c.GetProperty("passed").GetBoolean(),
                })
                .ToArray();
        }
    }

    // ---------------------------------------------------------------- vault

    private void RefreshVault_Click(object sender, RoutedEventArgs e) => _ = RefreshVaultAsync();

    private async Task RefreshVaultAsync()
    {
        var (json, error) = await _core.RunJsonAsync("vault", "list");
        if (json is null)
        {
            VaultNote.Text = error;
            return;
        }
        using (json)
        {
            var usage = json.RootElement.GetProperty("usage");
            VaultNote.Text = $"{usage.GetProperty("transactions").GetInt32()} transaction(s) · " +
                             $"{usage.GetProperty("backup_bytes").GetInt64() / 1024} KB backups · " +
                             $"{usage.GetProperty("journal_bytes").GetInt64() / 1024} KB journals";
            VaultGrid.ItemsSource = json.RootElement.GetProperty("transactions").EnumerateArray()
                .Select(t => new VaultRow
                {
                    Id = Text(t, "id"),
                    Label = Text(t, "label"),
                    State = Text(t, "state"),
                    Steps = $"{t.GetProperty("applied_steps").GetInt32()}/{t.GetProperty("steps").GetInt32()}",
                })
                .ToArray();
        }
    }

    private async void RestoreSelected_Click(object sender, RoutedEventArgs e)
    {
        if (VaultGrid.SelectedItem is not VaultRow row)
        {
            VaultNote.Text = "Select a transaction first.";
            return;
        }
        var confirm = MessageBox.Show(
            $"Restore the pre-state recorded by transaction {row.Id}?\n\n" +
            "Files edited after TaxPatcher wrote them are reported as conflicts and left untouched.",
            "Restore", MessageBoxButton.OKCancel, MessageBoxImage.Warning);
        if (confirm != MessageBoxResult.OK)
        {
            return;
        }

        var (json, error) = await _core.RunJsonAsync("restore", "--tx", row.Id);
        if (json is null)
        {
            VaultNote.Text = error;
            return;
        }
        using (json)
        {
            var report = json.RootElement.GetProperty("reports")[0];
            var conflicts = report.GetProperty("conflicts");
            VaultNote.Text = conflicts.GetArrayLength() == 0
                ? $"Restored {report.GetProperty("restored").GetArrayLength()} file(s)."
                : $"{report.GetProperty("restored").GetArrayLength()} file(s) restored, {conflicts.GetArrayLength()} conflict(s) left untouched (the file changed after the change was applied).";
        }
        await RefreshVaultAsync();
    }

    // ---------------------------------------------------------------- settings

    private void ReducedMotion_Changed(object sender, RoutedEventArgs e)
    {
        App.ReducedMotion = ReducedMotionCheck.IsChecked == true;
    }

    private void OpenData_Click(object sender, RoutedEventArgs e)
    {
        Directory.CreateDirectory(DataDirectory);
        Process.Start(new ProcessStartInfo("explorer.exe", DataDirectory) { UseShellExecute = true });
    }

    private async void StorageReport_Click(object sender, RoutedEventArgs e)
    {
        var (json, error) = await _core.RunJsonAsync("vault", "list");
        if (json is null)
        {
            StorageText.Text = error;
            return;
        }
        using (json)
        {
            var usage = json.RootElement.GetProperty("usage");
            var root = Text(json.RootElement, "root");
            StorageText.Text =
                $"Data folder: {DataDirectory}\nVault: {root}\n" +
                $"Transactions: {usage.GetProperty("transactions").GetInt32()}\n" +
                $"Backups: {usage.GetProperty("backup_bytes").GetInt64():N0} bytes\n" +
                $"Journals: {usage.GetProperty("journal_bytes").GetInt64():N0} bytes";
        }
    }

    // ---------------------------------------------------------------- live benchmark

    private System.Windows.Threading.DispatcherTimer? _liveTimer;
    private string? _liveStopFile;
    private string? _liveProgressFile;

    private async void LiveStart_Click(object sender, RoutedEventArgs e)
    {
        if (!int.TryParse(LivePid.Text.Trim(), out var pid) || pid <= 0)
        {
            LiveStatus.Text = "Enter the process id of the running game.";
            return;
        }
        if (!int.TryParse(LiveSeconds.Text.Trim(), out var seconds) || seconds < 1 || seconds > 3600)
        {
            LiveStatus.Text = "Seconds must be between 1 and 3600.";
            return;
        }
        if (!_core.Available)
        {
            LiveStatus.Text = "taxpatch.exe was not found next to the application.";
            return;
        }

        var dir = Path.Combine(DataDirectory, "bench");
        Directory.CreateDirectory(dir);
        _liveProgressFile = Path.Combine(dir, "live-progress.json");
        _liveStopFile = Path.Combine(dir, "live-stop.flag");
        File.Delete(_liveProgressFile);
        File.Delete(_liveStopFile);

        LiveStartButton.IsEnabled = false;
        LiveStopButton.IsEnabled = true;
        LiveCounter.Text = "0 intervals";
        LiveStatus.Text = "Session running — presentation events are being read from the selected process.";
        LiveResult.Text = string.Empty;

        _liveTimer = new System.Windows.Threading.DispatcherTimer
        {
            Interval = TimeSpan.FromMilliseconds(500),
        };
        _liveTimer.Tick += (_, _) => PollLiveProgress();
        _liveTimer.Start();

        var args = new List<string>
        {
            "bench", "live",
            "--pid", pid.ToString(),
            "--seconds", seconds.ToString(),
            "--target", string.IsNullOrWhiteSpace(BenchTarget.Text) ? "60" : BenchTarget.Text.Trim(),
            "--progress", _liveProgressFile,
            "--stop-file", _liveStopFile,
        };
        var result = await _core.RunAsync(args.ToArray());
        StopLiveTimer();
        LiveStartButton.IsEnabled = true;
        LiveStopButton.IsEnabled = false;
        if (!result.Ok)
        {
            LiveStatus.Text = string.IsNullOrWhiteSpace(result.StdErr)
                ? $"the session ended with code {result.ExitCode}"
                : result.StdErr.Trim();
            return;
        }
        try
        {
            using var doc = JsonDocument.Parse(result.StdOut);
            var record = doc.RootElement.GetProperty("record");
            var summary = record.GetProperty("summary");
            LiveStatus.Text = "Session finished. The run is stored with measured provenance.";
            LiveResult.Text =
                $"intervals: {summary.GetProperty("frames").GetInt32()}\n" +
                $"average: {summary.GetProperty("average_fps").GetDouble():F2} FPS\n" +
                $"1% low: {summary.GetProperty("low_1pct_fps").GetDouble():F2} FPS\n" +
                $"p99 frame time: {summary.GetProperty("p99_ms").GetDouble():F2} ms\n" +
                $"saved: {Text(doc.RootElement, "saved")}";
        }
        catch (Exception ex) when (ex is JsonException or System.Collections.Generic.KeyNotFoundException)
        {
            LiveStatus.Text = "The session ended but its result could not be read.";
        }
    }

    private void PollLiveProgress()
    {
        if (_liveProgressFile is null || !File.Exists(_liveProgressFile))
        {
            return;
        }
        try
        {
            using var doc = JsonDocument.Parse(File.ReadAllText(_liveProgressFile));
            var root = doc.RootElement;
            var intervals = root.GetProperty("intervals").GetInt32();
            var elapsed = root.GetProperty("elapsed_ms").GetDouble() / 1000.0;
            LiveCounter.Text = $"{intervals} intervals · {elapsed:F1} s";
            var state = Text(root, "state");
            if (state == "finished")
            {
                StopLiveTimer();
            }
        }
        catch (Exception ex) when (ex is IOException or JsonException)
        {
            // The core rewrites the file; a partially written read is simply retried next tick.
        }
    }

    private void StopLiveTimer()
    {
        _liveTimer?.Stop();
        _liveTimer = null;
    }

    private void LiveStop_Click(object sender, RoutedEventArgs e)
    {
        if (_liveStopFile is not null)
        {
            File.WriteAllText(_liveStopFile, "stop");
            LiveStatus.Text = "Stop requested — the session ends after the current poll.";
        }
    }

    // ---------------------------------------------------------------- database updates

    private string? _pendingUpdate;

    private async void DbChoose_Click(object sender, RoutedEventArgs e)
    {
        var dialog = new OpenFileDialog
        {
            Title = "Choose a signed compatibility update",
            Filter = "TaxPatcher database update (*.json)|*.json|All files (*.*)|*.*",
        };
        if (dialog.ShowDialog(this) != true)
        {
            return;
        }
        await ShowUpdateDiffAsync(dialog.FileName);
    }

    private async Task ShowUpdateDiffAsync(string path)
    {
        var (json, error) = await _core.RunJsonAsync("db", "verify", path);
        if (json is null)
        {
            _pendingUpdate = null;
            DbActivateButton.IsEnabled = false;
            DbStatus.Text = error;
            DbDiff.Text = string.Empty;
            return;
        }
        using (json)
        {
            var root = json.RootElement;
            _pendingUpdate = path;
            DbActivateButton.IsEnabled = true;
            DbStatus.Text =
                $"Verified against the pinned key. Version {root.GetProperty("version").GetInt32()}, " +
                $"issued {Text(root, "issued")}, {root.GetProperty("records").GetInt32()} records. " +
                "Nothing has been changed yet.";
            DbDiff.Text = Text(root, "diff");
        }
    }

    private async void DbActivate_Click(object sender, RoutedEventArgs e)
    {
        if (_pendingUpdate is null)
        {
            DbStatus.Text = "Choose and verify an update first.";
            return;
        }
        var (json, error) = await _core.RunJsonAsync("db", "import", _pendingUpdate, "--activate");
        if (json is null)
        {
            DbStatus.Text = error;
            return;
        }
        using (json)
        {
            var state = json.RootElement.GetProperty("state");
            DbStatus.Text =
                $"Activated version {state.GetProperty("installed_version").GetInt32()}. " +
                (state.GetProperty("has_previous").GetBoolean()
                    ? "The previous snapshot is kept as previous.json."
                    : "This is the first stored snapshot.");
            DbActivateButton.IsEnabled = false;
            _pendingUpdate = null;
        }
    }

    private async void DbStatus_Click(object sender, RoutedEventArgs e)
    {
        var (json, error) = await _core.RunJsonAsync("db", "status");
        if (json is null)
        {
            DbStatus.Text = error;
            return;
        }
        using (json)
        {
            var root = json.RootElement;
            if (root.TryGetProperty("state", out var state) && state.ValueKind == JsonValueKind.Object)
            {
                DbStatus.Text =
                    $"Installed update version {state.GetProperty("installed_version").GetInt32()}; " +
                    $"previous snapshot present: {root.GetProperty("previous_present").GetBoolean()}.";
            }
            else
            {
                DbStatus.Text = "No update has been activated; the bundled database is in use.";
            }
        }
    }

    // ---------------------------------------------------------------- helpers

    private static string Text(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.String
            ? value.GetString() ?? string.Empty
            : string.Empty;

    private static string Number(JsonElement element, string name) =>
        element.TryGetProperty(name, out var value) && value.ValueKind == JsonValueKind.Number
            ? value.GetInt64().ToString()
            : "unavailable";

    private static string ValueLabel(JsonElement value)
    {
        var kind = Text(value, "type");
        var raw = value.TryGetProperty("value", out var v) ? v : default;
        return kind switch
        {
            "quality" => $"level {raw.GetInt32()}",
            "integer" => raw.GetInt64().ToString(),
            "boolean" => raw.GetBoolean() ? "on" : "off",
            "choice" => raw.GetString() ?? string.Empty,
            _ => "unknown",
        };
    }
}
