using System.Text.Json.Serialization;

namespace Footprint.Desktop.Models;

/// <summary>State published by the Rust monitoring agent (camelCase JSON).</summary>
public sealed class OverviewState
{
    public long Seq { get; set; }
    public string UpdatedAt { get; set; } = "";
    public string Status { get; set; } = "";
    public bool MonitoringEnabled { get; set; }
    public bool ScanBusy { get; set; }
    public string ComputerName { get; set; } = "";
    public MemoryState Memory { get; set; } = new();
    public HistoryState History { get; set; } = new();
    public List<ProcessState> TopProcesses { get; set; } = new();
    public int ProcessCount { get; set; }
    public List<AlertState> Alerts { get; set; } = new();
    public GuardState Guard { get; set; } = new();
    public AuditState Audit { get; set; } = new();
    public DatabaseState Database { get; set; } = new();
}

public sealed class MemoryState
{
    public int LoadPercent { get; set; }
    public long TotalBytes { get; set; }
    public long UsedBytes { get; set; }
    public long AvailableBytes { get; set; }
    public long? CommittedBytes { get; set; }
    public long? CommitLimitBytes { get; set; }
    public string Pressure { get; set; } = "Normal";
    public int PressureLevel { get; set; }
}

public sealed class HistoryState
{
    public int IntervalSeconds { get; set; } = 2;
    public List<double> Samples { get; set; } = new();
}

public sealed class ProcessState
{
    public int Pid { get; set; }
    public string Name { get; set; } = "";
    public string? ExePath { get; set; }
    public long PrivateBytes { get; set; }
    public long WorkingSetBytes { get; set; }
    public long PeakBytes { get; set; }
}

public sealed class AlertState
{
    public string Severity { get; set; } = "info";
    public string Kind { get; set; } = "";
    public string Message { get; set; } = "";
    public string CreatedAt { get; set; } = "";
    public string Time { get; set; } = "";
    public string? ProcessName { get; set; }
    public int? Pid { get; set; }
    public long? Bytes { get; set; }
}

public sealed class GuardState
{
    public bool MonitoringEnabled { get; set; }
    public string Pressure { get; set; } = "Normal";
    public int ActiveAlerts { get; set; }
    public AlertState? LatestIssue { get; set; }
}

public sealed class AuditState
{
    public int SnapshotCount { get; set; }
    public string LastSnapshotAt { get; set; } = "";
    public string Summary { get; set; } = "";
    public List<AuditChangeState> RecentChanges { get; set; } = new();
}

public sealed class AuditChangeState
{
    public string Severity { get; set; } = "info";
    public string Kind { get; set; } = "";
    public string Message { get; set; } = "";
}

public sealed class DatabaseState
{
    public string Path { get; set; } = "";
    public long SizeBytes { get; set; }
    public int SchemaVersion { get; set; }
}

public sealed class HelloState
{
    public string Agent { get; set; } = "";
    public int ProtocolVersion { get; set; }
    public string AgentVersion { get; set; } = "";
    public int Pid { get; set; }
    public string ComputerName { get; set; } = "";
    public List<string> Capabilities { get; set; } = new();
}

public sealed class ScanNowResult
{
    public string Message { get; set; } = "";
    public int SnapshotCount { get; set; }
    public string LastSnapshotAt { get; set; } = "";
}

[JsonSerializable(typeof(OverviewState))]
[JsonSerializable(typeof(HelloState))]
[JsonSerializable(typeof(ScanNowResult))]
internal partial class AgentJsonContext : JsonSerializerContext
{
}
