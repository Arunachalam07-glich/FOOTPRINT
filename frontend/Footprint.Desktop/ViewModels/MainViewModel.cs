using System.Collections.ObjectModel;
using System.Globalization;
using System.Windows;
using System.Windows.Data;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Threading;
using Footprint.Desktop.Interop;
using Footprint.Desktop.Models;
using Footprint.Desktop.Services;

namespace Footprint.Desktop.ViewModels;

public sealed class ProcessRowVm : ObservableObject
{
    public int Pid { get; init; }
    public string Name { get; init; } = "";
    public string FriendlyName { get; init; } = "";
    public long PrivateBytes { get; init; }
    public long WorkingSetBytes { get; init; }
    public long PeakBytes { get; init; }
    public string? ExePath { get; init; }
    public ImageSource? Icon { get; init; }
    public double Share { get; init; }
    public string PrivateText => Fmt.BytesShort(PrivateBytes);
    public string WorkingText => Fmt.BytesShort(WorkingSetBytes);
    public string PeakText => Fmt.BytesShort(PeakBytes);
    public string PidText => "PID " + Pid;
}

public sealed class AuditChangeVm : ObservableObject
{
    public string Severity { get; init; } = "info";
    public string Title { get; init; } = "";
    public string Message { get; init; } = "";
}

public sealed class MainViewModel : ObservableObject
{
    private readonly AgentClient _agent;
    private readonly Dispatcher _dispatcher;
    private DesktopSettings _settings;
    private OverviewState? _state;
    private bool _sidebarOpen = true;
    private string _selectedNav = "Overview";
    private bool _metricPrivate = true;
    private bool _dialogOpen;
    private string _dialogTitle = "";
    private string _dialogSubtitle = "";
    private ObservableCollection<KeyValuePair<string, string>> _dialogRows = new();
    private ObservableCollection<AlertView> _dialogAlerts = new();
    private ObservableCollection<AlertView> _recentAlerts = new();
    private ObservableCollection<ProcessRowVm> _topProcesses = new();
    private ObservableCollection<AuditChangeVm> _recentChanges = new();
    private ThemePalette _theme = ThemeService.Resolve("midnight");
    private string _themeId = "midnight";
    private string _connectionDetail = "";
    private ConnectionState _connectionState = ConnectionState.Connecting;
    private bool _loading = true;
    private string _loadingMessage = "Starting FOOTPRINT...";
    private string _statusText = "Connecting to the monitoring agent...";
    private string _lastUpdated = "";
    private string _computerName = "This PC";
    private int _memoryLoad;
    private string _memoryUsedText = "0 GB";
    private string _memoryTotalText = "0 GB";
    private string _memoryAvailableText = "0 GB";
    private string _committedText = "—";
    private string _commitLimitText = "—";
    private double _committedRatio;
    private string _committedStatus = "Waiting for data.";
    private string _pressureText = "Normal";
    private int _pressureLevel;
    private List<double> _historySamples = new();
    private int _historyInterval = 2;
    private double _historyMin;
    private double _historyMax;
    private string _auditSnapshotCountText = "0";
    private string _auditLastSnapshotText = "No snapshots yet";
    private string _auditSummaryText = "Capture two snapshots to compare installed-software changes.";
    private string _guardActiveText = "0 active alerts";
    private string _guardLatestText = "No issues detected";
    private int _guardActiveCount;
    private bool _realTimeMonitoring = true;
    private bool _monitoringEnabled = true;
    private bool _notifications = true;
    private bool _reducedMotion;
    private int _animationMs = 200;
    private bool _backgroundMonitoring;
    private int _processCount;
    private string _processCountText = "0 processes";
    private string _scanButtonText = "Scan now";
    private bool _scanBusy;

    public MainViewModel(AgentClient agent, DesktopSettings settings)
    {
        _agent = agent;
        _settings = settings;
        _dispatcher = Application.Current.Dispatcher;
        _notifications = settings.Notifications;
        _reducedMotion = settings.ReducedMotion;
        _animationMs = settings.AnimationMs;
        _backgroundMonitoring = settings.BackgroundMonitoring;
        _agent.BackgroundMonitoring = settings.BackgroundMonitoring;
        Motion.Configure(_reducedMotion, _animationMs);

        _agent.StateReceived += state => _dispatcher.BeginInvoke(() => ApplyState(state));
        _agent.ConnectionChanged += (state, detail) => _dispatcher.BeginInvoke(() =>
        {
            ConnectionState = state;
            ConnectionDetail = detail;
            if (state == ConnectionState.Connected && _loading)
            {
                LoadingMessage = "Loading monitoring data...";
            }
            if (state == ConnectionState.Unavailable)
            {
                Loading = false;
                StatusText = detail;
            }
        });

        ScanNowCommand = new RelayCommand(async _ => await ScanNowAsync(), _ => !ScanBusy);
        ToggleMonitoringCommand = new RelayCommand(async _ => await ToggleMonitoringAsync());
        ShowAlertsCommand = new RelayCommand(_ => ShowAlerts());
        ShowProcessDetailsCommand = new RelayCommand(p => ShowProcessDetails((ProcessRowVm?)p));
        ShowAuditHistoryCommand = new RelayCommand(_ => ShowAuditHistory());
        CloseDialogCommand = new RelayCommand(_ => CloseDialog());
        ToggleSidebarCommand = new RelayCommand(_ => SidebarOpen = !SidebarOpen);
        NavCommand = new RelayCommand(p =>
        {
            var id = (string?)p ?? "Home";
            SelectedNav = id;
            if (id != "Overview")
            {
                ShowInfoDialog(id);
            }
        });
        ChangeThemeCommand = new RelayCommand(p => ChangeTheme((string?)p));
        ToggleMetricCommand = new RelayCommand(p => MetricPrivate = ((string?)p) != "working");
        OpenUnmigratedCommand = new RelayCommand(p => ShowInfoDialog((string?)p));
        SetRealTimeMonitoringCommand = new RelayCommand(async _ => await SetRealTimeMonitoringAsync());
        SaveSettingsCommand = new RelayCommand(_ => SaveSettings());
        RetryConnectionCommand = new RelayCommand(async _ => await RetryConnectionAsync());
    }

    public AgentClient Agent => _agent;
    public ObservableCollection<ProcessRowVm> TopProcesses { get => _topProcesses; set => Set(ref _topProcesses, value); }
    public ObservableCollection<AlertView> RecentAlerts { get => _recentAlerts; set => Set(ref _recentAlerts, value); }
    public ObservableCollection<AuditChangeVm> RecentChanges { get => _recentChanges; set => Set(ref _recentChanges, value); }
    public ObservableCollection<KeyValuePair<string, string>> DialogRows { get => _dialogRows; set => Set(ref _dialogRows, value); }
    public ObservableCollection<AlertView> DialogAlerts { get => _dialogAlerts; set => Set(ref _dialogAlerts, value); }

    public bool SidebarOpen { get => _sidebarOpen; set => Set(ref _sidebarOpen, value); }
    public string SelectedNav { get => _selectedNav; set => Set(ref _selectedNav, value); }
    public bool MetricPrivate { get => _metricPrivate; set => Set(ref _metricPrivate, value); }
    public bool DialogOpen { get => _dialogOpen; set => Set(ref _dialogOpen, value); }
    public string DialogTitle { get => _dialogTitle; set => Set(ref _dialogTitle, value); }
    public string DialogSubtitle { get => _dialogSubtitle; set => Set(ref _dialogSubtitle, value); }
    public ThemePalette CurrentTheme { get => _theme; set => Set(ref _theme, value); }
    public string ThemeId { get => _themeId; set => Set(ref _themeId, value); }
    public string ConnectionDetail { get => _connectionDetail; set => Set(ref _connectionDetail, value); }
    public ConnectionState ConnectionState { get => _connectionState; set => Set(ref _connectionState, value); }
    public bool Loading { get => _loading; set => Set(ref _loading, value); }
    public string LoadingMessage { get => _loadingMessage; set => Set(ref _loadingMessage, value); }
    public string StatusText { get => _statusText; set => Set(ref _statusText, value); }
    public string LastUpdated { get => _lastUpdated; set => Set(ref _lastUpdated, value); }
    public string ComputerName { get => _computerName; set => Set(ref _computerName, value); }
    public int MemoryLoad { get => _memoryLoad; set => Set(ref _memoryLoad, value); }
    public string MemoryUsedText { get => _memoryUsedText; set => Set(ref _memoryUsedText, value); }
    public string MemoryTotalText { get => _memoryTotalText; set => Set(ref _memoryTotalText, value); }
    public string MemoryAvailableText { get => _memoryAvailableText; set => Set(ref _memoryAvailableText, value); }
    public string CommittedText { get => _committedText; set => Set(ref _committedText, value); }
    public string CommitLimitText { get => _commitLimitText; set => Set(ref _commitLimitText, value); }
    public double CommittedRatio { get => _committedRatio; set => Set(ref _committedRatio, value); }
    public string CommittedStatus { get => _committedStatus; set => Set(ref _committedStatus, value); }
    public string PressureText { get => _pressureText; set => Set(ref _pressureText, value); }
    public int PressureLevel { get => _pressureLevel; set => Set(ref _pressureLevel, value); }
    public List<double> HistorySamples { get => _historySamples; set => Set(ref _historySamples, value); }
    public int HistoryInterval { get => _historyInterval; set => Set(ref _historyInterval, value); }
    public double HistoryMin { get => _historyMin; set => Set(ref _historyMin, value); }
    public double HistoryMax { get => _historyMax; set => Set(ref _historyMax, value); }
    public string AuditSnapshotCountText { get => _auditSnapshotCountText; set => Set(ref _auditSnapshotCountText, value); }
    public string AuditLastSnapshotText { get => _auditLastSnapshotText; set => Set(ref _auditLastSnapshotText, value); }
    public string AuditSummaryText { get => _auditSummaryText; set => Set(ref _auditSummaryText, value); }
    public string GuardActiveText { get => _guardActiveText; set => Set(ref _guardActiveText, value); }
    public string GuardLatestText { get => _guardLatestText; set => Set(ref _guardLatestText, value); }
    public int GuardActiveCount { get => _guardActiveCount; set => Set(ref _guardActiveCount, value); }
    public bool RealTimeMonitoring { get => _realTimeMonitoring; set => Set(ref _realTimeMonitoring, value); }
    public bool MonitoringEnabled { get => _monitoringEnabled; set => Set(ref _monitoringEnabled, value); }
    public bool Notifications { get => _notifications; set => Set(ref _notifications, value); }
    public bool ReducedMotion { get => _reducedMotion; set { if (Set(ref _reducedMotion, value)) { Motion.Configure(value, _animationMs); SaveSettings(); } } }
    public int AnimationMs { get => _animationMs; set { if (Set(ref _animationMs, Math.Clamp(value, 0, 1000))) { Motion.Configure(_reducedMotion, value); SaveSettings(); } } }
    public bool BackgroundMonitoring { get => _backgroundMonitoring; set { if (Set(ref _backgroundMonitoring, value)) { _agent.BackgroundMonitoring = value; SaveSettings(); } } }
    public int ProcessCount { get => _processCount; set => Set(ref _processCount, value); }
    public string ProcessCountText { get => _processCountText; set => Set(ref _processCountText, value); }
    public string ScanButtonText { get => _scanButtonText; set => Set(ref _scanButtonText, value); }
    public bool ScanBusy { get => _scanBusy; set => Set(ref _scanBusy, value); }

    public ICommand ScanNowCommand { get; }
    public ICommand ToggleMonitoringCommand { get; }
    public ICommand ShowAlertsCommand { get; }
    public ICommand ShowProcessDetailsCommand { get; }
    public ICommand ShowAuditHistoryCommand { get; }
    public ICommand CloseDialogCommand { get; }
    public ICommand ToggleSidebarCommand { get; }
    public ICommand NavCommand { get; }
    public ICommand ChangeThemeCommand { get; }
    public ICommand ToggleMetricCommand { get; }
    public ICommand OpenUnmigratedCommand { get; }
    public ICommand SetRealTimeMonitoringCommand { get; }
    public ICommand SaveSettingsCommand { get; }
    public ICommand RetryConnectionCommand { get; }

    private void ApplyState(OverviewState state)
    {
        _state = state;
        ComputerName = state.ComputerName;
        LastUpdated = state.UpdatedAt;
        StatusText = state.Status;
        MonitoringEnabled = state.MonitoringEnabled;
        ScanBusy = state.ScanBusy;
        ScanButtonText = state.ScanBusy ? "Scanning..." : "Scan now";

        MemoryLoad = state.Memory.LoadPercent;
        MemoryUsedText = Fmt.BytesShort(state.Memory.UsedBytes);
        MemoryTotalText = Fmt.BytesShort(state.Memory.TotalBytes);
        MemoryAvailableText = Fmt.BytesShort(state.Memory.AvailableBytes);
        PressureText = state.Memory.Pressure;
        PressureLevel = state.Memory.PressureLevel;

        if (state.Memory.CommittedBytes is long committed && state.Memory.CommitLimitBytes is long limit && limit > 0)
        {
            CommittedText = Fmt.BytesShort(committed);
            CommitLimitText = Fmt.BytesShort(limit);
            CommittedRatio = Math.Clamp(committed / (double)limit, 0, 1);
            var pct = committed * 100.0 / limit;
            CommittedStatus = pct >= 85
                ? "Commit usage is high."
                : pct >= 70
                    ? "Commit usage is elevated."
                    : "Commit usage is within normal range.";
        }
        else
        {
            CommittedText = "Not available";
            CommitLimitText = "Not available";
            CommittedRatio = 0;
            CommittedStatus = "Committed memory is not exposed by this system.";
        }

        var samples = state.History.Samples;
        HistorySamples = samples.Count > 120 ? samples.TakeLast(120).ToList() : samples.ToList();
        HistoryInterval = Math.Max(1, state.History.IntervalSeconds);
        HistoryMin = HistorySamples.Count > 0 ? HistorySamples.Min() : 0;
        HistoryMax = HistorySamples.Count > 0 ? HistorySamples.Max() : 0;

        ProcessCount = state.ProcessCount;
        ProcessCountText = $"{state.ProcessCount} processes";
        var maxPrivate = state.TopProcesses.Count > 0 ? state.TopProcesses.Max(x => x.PrivateBytes) : 1;
        var rows = state.TopProcesses.Select(p => new ProcessRowVm
        {
            Pid = p.Pid,
            Name = p.Name,
            FriendlyName = Fmt.FriendlyProcessName(p.Name, p.ExePath),
            PrivateBytes = p.PrivateBytes,
            WorkingSetBytes = p.WorkingSetBytes,
            PeakBytes = p.PeakBytes,
            ExePath = p.ExePath,
            Icon = IconCache.Get(p.ExePath),
            Share = p.PrivateBytes / (double)Math.Max(1, maxPrivate),
        }).ToList();
        _topProcesses.Clear();
        foreach (var r in rows) _topProcesses.Add(r);

        var alerts = state.Alerts.Select(AlertHumanizer.Humanize).ToList();
        _recentAlerts.Clear();
        foreach (var a in alerts.Take(4)) _recentAlerts.Add(a);
        GuardActiveCount = state.Guard.ActiveAlerts;
        GuardActiveText = state.Guard.ActiveAlerts == 0
            ? "No active alerts"
            : state.Guard.ActiveAlerts == 1
                ? "1 active alert"
                : $"{state.Guard.ActiveAlerts} active alerts";
        if (state.Guard.LatestIssue is { } issue)
        {
            GuardLatestText = AlertHumanizer.Humanize(issue).Title;
        }
        else
        {
            GuardLatestText = "No issues detected";
        }

        AuditSnapshotCountText = state.Audit.SnapshotCount.ToString(CultureInfo.InvariantCulture);
        AuditLastSnapshotText = string.IsNullOrWhiteSpace(state.Audit.LastSnapshotAt)
            ? "No snapshots yet"
            : state.Audit.LastSnapshotAt;
        AuditSummaryText = string.IsNullOrWhiteSpace(state.Audit.Summary)
            ? "Capture two snapshots to compare installed-software changes."
            : state.Audit.Summary;
        _recentChanges.Clear();
        foreach (var c in state.Audit.RecentChanges)
        {
            _recentChanges.Add(new AuditChangeVm
            {
                Severity = c.Severity,
                Title = c.Kind switch
                {
                    "added_service" => "New service",
                    "removed_service" => "Removed service",
                    "added_task" => "New scheduled task",
                    "removed_task" => "Removed task",
                    "added_startup" => "New startup entry",
                    "removed_startup" => "Removed startup entry",
                    "added_process" => "New process",
                    "removed_process" => "Removed process",
                    _ => "System change",
                },
                Message = c.Message,
            });
        }

        RealTimeMonitoring = state.MonitoringEnabled;

        Loading = false;
    }

    private async Task ScanNowAsync()
    {
        if (ScanBusy)
        {
            return;
        }
        ScanBusy = true;
        StatusText = "Scanning system...";
        try
        {
            var result = await _agent.ScanNowAsync();
            StatusText = result.Message;
            if (_state is not null)
            {
                _state.Audit.SnapshotCount = result.SnapshotCount;
                _state.Audit.LastSnapshotAt = result.LastSnapshotAt;
                AuditSnapshotCountText = result.SnapshotCount.ToString(CultureInfo.InvariantCulture);
                AuditLastSnapshotText = string.IsNullOrWhiteSpace(result.LastSnapshotAt)
                    ? "No snapshots yet"
                    : result.LastSnapshotAt;
            }
        }
        catch (AgentException ex)
        {
            StatusText = ex.Message;
        }
        finally
        {
            ScanBusy = false;
            ScanButtonText = "Scan now";
        }
    }

    private async Task ToggleMonitoringAsync()
    {
        try
        {
            var next = !MonitoringEnabled;
            await _agent.SetMonitoringAsync(next);
            MonitoringEnabled = next;
            StatusText = next ? "Monitoring resumed." : "Monitoring paused.";
        }
        catch (AgentException ex)
        {
            StatusText = ex.Message;
        }
    }

    private async Task SetRealTimeMonitoringAsync()
    {
        try
        {
            await _agent.SetMonitoringAsync(RealTimeMonitoring);
            StatusText = RealTimeMonitoring ? "Real-time monitoring enabled." : "Real-time monitoring paused.";
        }
        catch (AgentException ex)
        {
            StatusText = ex.Message;
            RealTimeMonitoring = _state?.MonitoringEnabled ?? true;
        }
    }

    private void ShowAlerts()
    {
        SelectedNav = "Alerts";
        DialogTitle = "Recent alerts";
        DialogSubtitle = "Human-readable summaries with the original diagnostics in the details section.";
        DialogRows.Clear();
        DialogAlerts.Clear();
        if (_state is null)
        {
            return;
        }
        foreach (var alert in _state.Alerts.Select(AlertHumanizer.Humanize))
        {
            DialogAlerts.Add(alert);
        }
        DialogOpen = true;
    }

    private void ShowProcessDetails(ProcessRowVm? row)
    {
        if (row is null)
        {
            return;
        }
        DialogTitle = row.FriendlyName;
        DialogSubtitle = "Process details from the latest monitoring sample.";
        DialogAlerts.Clear();
        DialogRows.Clear();
        DialogRows.Add(new KeyValuePair<string, string>("Process", row.Name));
        DialogRows.Add(new KeyValuePair<string, string>("PID", row.Pid.ToString(CultureInfo.InvariantCulture)));
        DialogRows.Add(new KeyValuePair<string, string>("Private memory", Fmt.Bytes(row.PrivateBytes)));
        DialogRows.Add(new KeyValuePair<string, string>("Working set", Fmt.Bytes(row.WorkingSetBytes)));
        DialogRows.Add(new KeyValuePair<string, string>("Peak working set", Fmt.Bytes(row.PeakBytes)));
        DialogRows.Add(new KeyValuePair<string, string>("Executable", string.IsNullOrWhiteSpace(row.ExePath) ? "Not available" : row.ExePath!));
        DialogOpen = true;
    }

    private void ShowAuditHistory()
    {
        SelectedNav = "Audit";
        DialogTitle = "Footprint audit";
        DialogSubtitle = "Stored snapshots and the latest detected changes.";
        DialogAlerts.Clear();
        DialogRows.Clear();
        if (_state is null)
        {
            return;
        }
        DialogRows.Add(new KeyValuePair<string, string>("Snapshots stored", _state.Audit.SnapshotCount.ToString(CultureInfo.InvariantCulture)));
        DialogRows.Add(new KeyValuePair<string, string>("Last audit", string.IsNullOrWhiteSpace(_state.Audit.LastSnapshotAt) ? "No snapshots yet" : _state.Audit.LastSnapshotAt));
        DialogRows.Add(new KeyValuePair<string, string>("Summary", string.IsNullOrWhiteSpace(_state.Audit.Summary) ? "No comparison available yet." : _state.Audit.Summary));
        if (_state.Audit.RecentChanges.Count == 0)
        {
            DialogRows.Add(new KeyValuePair<string, string>("Changes", "Capture at least two snapshots to compare installed-software changes."));
        }
        foreach (var change in _state.Audit.RecentChanges)
        {
            DialogRows.Add(new KeyValuePair<string, string>(change.Kind, change.Message));
        }
        DialogOpen = true;
    }

    private void ShowInfoDialog(string? topic)
    {
        DialogTitle = topic ?? "Coming in the next milestone";
        DialogSubtitle = "This page is part of the full migration and is not implemented in the Overview prototype.";
        DialogRows.Clear();
        DialogAlerts.Clear();
        DialogRows.Add(new KeyValuePair<string, string>("Available now", "Overview, real monitoring data, scan, alerts and settings."));
        DialogRows.Add(new KeyValuePair<string, string>("Slint fallback", "Use footprint-ui.exe for the full ten-page interface."));
        DialogOpen = true;
    }

    private void CloseDialog()
    {
        DialogOpen = false;
    }

    private void ChangeTheme(string? id)
    {
        if (string.IsNullOrWhiteSpace(id))
        {
            return;
        }
        var palette = ThemeService.Resolve(id);
        CurrentTheme = palette;
        ThemeId = palette.Id;
        ThemeService.SaveActive(palette.Id);
        var prefs = ThemeService.LoadPreferences();
        var backdrop = ThemeService.BackdropChoice(prefs, palette);
        var hwnd = WindowHandle;
        Application.Current.Dispatcher.Invoke(() =>
        {
            ThemeService.Apply(palette, false);
            if (hwnd != IntPtr.Zero)
            {
                var result = Dwm.Apply(hwnd, palette.Dark, backdrop, true);
                ThemeService.Apply(palette, result.Native);
            }
        });
        Motion.Configure(ReducedMotion, palette.AnimationMs);
        AnimationMs = palette.AnimationMs;
    }

    private IntPtr WindowHandle { get; set; }

    public void SetWindowHandle(IntPtr handle)
    {
        WindowHandle = handle;
    }

    private void SaveSettings()
    {
        _settings.Notifications = Notifications;
        _settings.ReducedMotion = ReducedMotion;
        _settings.AnimationMs = AnimationMs;
        _settings.BackgroundMonitoring = BackgroundMonitoring;
        SettingsService.Save(_settings);
    }

    private async Task RetryConnectionAsync()
    {
        Loading = true;
        LoadingMessage = "Reconnecting to the monitoring agent...";
        await _agent.StartAsync();
    }
}
