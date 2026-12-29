using System.Globalization;
using System.IO;
using System.Runtime.InteropServices;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Media.Imaging;

namespace Footprint.Desktop.Services;

public static class Fmt
{
    public static string Bytes(long bytes)
    {
        if (bytes >= 1L << 30)
        {
            return (bytes / (double)(1L << 30)).ToString("0.00", CultureInfo.InvariantCulture) + " GiB";
        }
        if (bytes >= 1L << 20)
        {
            return (bytes / (double)(1L << 20)).ToString("0.0", CultureInfo.InvariantCulture) + " MB";
        }
        if (bytes >= 1L << 10)
        {
            return (bytes / (double)(1L << 10)).ToString("0", CultureInfo.InvariantCulture) + " KB";
        }
        return bytes.ToString(CultureInfo.InvariantCulture) + " B";
    }

    public static string BytesShort(long bytes)
    {
        if (bytes >= 1L << 30)
        {
            return (bytes / (double)(1L << 30)).ToString("0.00", CultureInfo.InvariantCulture) + " GB";
        }
        if (bytes >= 1L << 20)
        {
            return (bytes / (double)(1L << 20)).ToString("0", CultureInfo.InvariantCulture) + " MB";
        }
        return (bytes / (double)(1L << 10)).ToString("0", CultureInfo.InvariantCulture) + " KB";
    }

    /// <summary>Readable product name for a process, or a cleaned-up file name.</summary>
    public static string FriendlyProcessName(string processName, string? exePath)
    {
        var trimmed = processName;
        if (trimmed.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            trimmed = trimmed[..^4];
        }
        if (!string.IsNullOrWhiteSpace(exePath) && File.Exists(exePath))
        {
            try
            {
                var info = System.Diagnostics.FileVersionInfo.GetVersionInfo(exePath);
                foreach (var candidate in new[] { info.ProductName, info.FileDescription })
                {
                    if (!string.IsNullOrWhiteSpace(candidate) &&
                        !candidate.Contains("Microsoft", StringComparison.OrdinalIgnoreCase) &&
                        candidate.Length <= 42)
                    {
                        return candidate.Trim();
                    }
                }
            }
            catch
            {
                // Metadata is optional; fall back to the file name.
            }
        }
        var parts = trimmed.Split(['-', '_', '.'], StringSplitOptions.RemoveEmptyEntries);
        return string.Join(' ', parts.Select(p =>
            p.Length <= 3 && p.All(char.IsDigit) ? p : char.ToUpperInvariant(p[0]) + p[1..]));
    }

    public static string CleanProcessName(string? processName)
    {
        if (string.IsNullOrWhiteSpace(processName))
        {
            return "An application";
        }
        var trimmed = processName.Trim();
        if (trimmed.EndsWith(".exe", StringComparison.OrdinalIgnoreCase))
        {
            trimmed = trimmed[..^4];
        }
        var parts = trimmed.Split(['-', '_', '.'], StringSplitOptions.RemoveEmptyEntries);
        return string.Join(' ', parts.Select(p =>
            p.Length <= 3 && p.All(char.IsDigit) ? p : char.ToUpperInvariant(p[0]) + p[1..]));
    }
}

/// <summary>Readable notification built from a raw guard alert.</summary>
public sealed class AlertView
{
    public required string Severity { get; init; }
    public required string Kind { get; init; }
    public required string Title { get; init; }
    public required string Detail { get; init; }
    public required string Time { get; init; }
    public required string RawMessage { get; init; }
    public string? ProcessName { get; init; }
    public int? Pid { get; init; }
    public string SeverityLabel => Severity.ToLowerInvariant() switch
    {
        "critical" => "Critical",
        "warning" => "Warning",
        _ => "Information",
    };
}

public static partial class AlertHumanizer
{
    [GeneratedRegex(@"Process (.+?) \(PID (\d+)\) private memory (\d+) bytes exceeds threshold")]
    private static partial Regex HighMemoryRegex();

    [GeneratedRegex(@"Rapid memory growth in (.+?) \(PID (\d+)\): (\d+) bytes")]
    private static partial Regex RapidGrowthRegex();

    [GeneratedRegex(@"Suspected memory leak in (.+?) \(PID (\d+)\)")]
    private static partial Regex LeakRegex();

    [GeneratedRegex(@"(\d+)%")]
    private static partial Regex PercentRegex();

    public static AlertView Humanize(Models.AlertState a)
    {
        var kind = a.Kind ?? "";
        var message = a.Message ?? "";
        var severity = (a.Severity ?? "info").ToLowerInvariant();
        var time = string.IsNullOrWhiteSpace(a.Time) ? "" : a.Time;

        switch (kind)
        {
            case "process_high_memory":
            {
                var (name, pid, bytes) = ParseHighMemory(a, message);
                var friendly = Fmt.CleanProcessName(name);
                var detail = bytes is > 0
                    ? $"{friendly} is using approximately {Fmt.Bytes(bytes.Value)} of private memory."
                    : $"{friendly} is above the configured private-memory threshold.";
                return new AlertView
                {
                    Severity = severity,
                    Kind = kind,
                    Title = "High memory usage",
                    Detail = detail,
                    Time = time,
                    RawMessage = message,
                    ProcessName = friendly,
                    Pid = pid,
                };
            }
            case "rapid_memory_growth":
            {
                var (name, pid, bytes) = ParseRapid(a, message);
                var friendly = Fmt.CleanProcessName(name);
                var detail = bytes is > 0
                    ? $"{friendly} grew by about {Fmt.Bytes(bytes.Value)} in a short period."
                    : $"{friendly} is growing quickly.";
                return new AlertView
                {
                    Severity = severity,
                    Kind = kind,
                    Title = "Rapid memory growth",
                    Detail = detail,
                    Time = time,
                    RawMessage = message,
                    ProcessName = friendly,
                    Pid = pid,
                };
            }
            case "suspected_memory_leak":
            {
                var m = LeakRegex().Match(message);
                var name = m.Success ? m.Groups[1].Value : a.ProcessName;
                var pid = m.Success ? int.Parse(m.Groups[2].Value, CultureInfo.InvariantCulture) : a.Pid;
                var friendly = Fmt.CleanProcessName(name);
                return new AlertView
                {
                    Severity = severity,
                    Kind = kind,
                    Title = "Possible memory leak",
                    Detail = $"{friendly} kept growing over several samples and has not released that memory.",
                    Time = time,
                    RawMessage = message,
                    ProcessName = friendly,
                    Pid = pid,
                };
            }
            case "system_pressure":
            {
                var percent = PercentRegex().Match(message);
                var detail = percent.Success
                    ? $"System memory pressure stayed high at {percent.Groups[1].Value}% of physical memory."
                    : "System memory pressure stayed high for several samples.";
                return new AlertView
                {
                    Severity = severity,
                    Kind = kind,
                    Title = "Memory pressure",
                    Detail = detail,
                    Time = time,
                    RawMessage = message,
                };
            }
            case "system_pressure_recovery":
                return new AlertView
                {
                    Severity = "info",
                    Kind = kind,
                    Title = "Memory pressure recovered",
                    Detail = "System memory returned to the normal range.",
                    Time = time,
                    RawMessage = message,
                };
            default:
                return new AlertView
                {
                    Severity = severity,
                    Kind = kind,
                    Title = severity == "critical" ? "Critical alert" : "Memory alert",
                    Detail = message,
                    Time = time,
                    RawMessage = message,
                    ProcessName = a.ProcessName,
                    Pid = a.Pid,
                };
        }
    }

    private static (string? Name, int? Pid, long? Bytes) ParseHighMemory(Models.AlertState a, string message)
    {
        string? name = a.ProcessName;
        int? pid = a.Pid;
        long? bytes = a.Bytes;
        var m = HighMemoryRegex().Match(message);
        if (m.Success)
        {
            name ??= m.Groups[1].Value;
            if (pid is null)
            {
                pid = int.Parse(m.Groups[2].Value, CultureInfo.InvariantCulture);
            }
            if (bytes is null)
            {
                bytes = long.Parse(m.Groups[3].Value, CultureInfo.InvariantCulture);
            }
        }
        return (name, pid, bytes);
    }

    private static (string? Name, int? Pid, long? Bytes) ParseRapid(Models.AlertState a, string message)
    {
        string? name = a.ProcessName;
        int? pid = a.Pid;
        long? bytes = a.Bytes;
        var m = RapidGrowthRegex().Match(message);
        if (m.Success)
        {
            name ??= m.Groups[1].Value;
            if (pid is null)
            {
                pid = int.Parse(m.Groups[2].Value, CultureInfo.InvariantCulture);
            }
            if (bytes is null)
            {
                bytes = long.Parse(m.Groups[3].Value, CultureInfo.InvariantCulture);
            }
        }
        return (name, pid, bytes);
    }
}

/// <summary>Caches application icons extracted from executable paths.</summary>
public static class IconCache
{
    private const uint SHGFI_ICON = 0x100;
    private const uint SHGFI_LARGEICON = 0x0;
    private const int MAX_CACHE = 64;

    private static readonly Dictionary<string, ImageSource?> Cache = new(StringComparer.OrdinalIgnoreCase);
    private static readonly LinkedList<string> Lru = new();
    private static readonly Dictionary<string, LinkedListNode<string>> LruNodes = new(StringComparer.OrdinalIgnoreCase);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    private struct SHFILEINFO
    {
        public IntPtr hIcon;
        public int iIcon;
        public uint dwAttributes;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 260)]
        public string szDisplayName;
        [MarshalAs(UnmanagedType.ByValTStr, SizeConst = 80)]
        public string szTypeName;
    }

    [DllImport("shell32.dll", CharSet = CharSet.Unicode)]
    private static extern IntPtr SHGetFileInfo(string pszPath, uint dwFileAttributes, ref SHFILEINFO psfi, uint cbFileInfo, uint uFlags);

    [DllImport("user32.dll", SetLastError = true)]
    private static extern bool DestroyIcon(IntPtr hIcon);

    public static ImageSource? Get(string? exePath)
    {
        if (string.IsNullOrWhiteSpace(exePath))
        {
            return null;
        }
        if (Cache.TryGetValue(exePath, out var cached))
        {
            TouchLru(exePath);
            return cached;
        }
        ImageSource? result = null;
        try
        {
            if (File.Exists(exePath))
            {
                var info = new SHFILEINFO();
                var res = SHGetFileInfo(exePath, 0, ref info, (uint)Marshal.SizeOf<SHFILEINFO>(), SHGFI_ICON | SHGFI_LARGEICON);
                if (res != IntPtr.Zero && info.hIcon != IntPtr.Zero)
                {
                    result = Imaging.CreateBitmapSourceFromHIcon(
                        info.hIcon, Int32Rect.Empty, BitmapSizeOptions.FromWidthAndHeight(32, 32));
                    result.Freeze();
                    DestroyIcon(info.hIcon);
                }
            }
        }
        catch
        {
            result = null;
        }
        if (Cache.Count >= MAX_CACHE)
        {
            EvictOldest();
        }
        Cache[exePath] = result;
        var node = Lru.AddLast(exePath);
        LruNodes[exePath] = node;
        return result;
    }

    private static void TouchLru(string key)
    {
        if (LruNodes.TryGetValue(key, out var node))
        {
            Lru.Remove(node);
            var moved = Lru.AddLast(key);
            LruNodes[key] = moved;
        }
    }

    private static void EvictOldest()
    {
        if (Lru.First is null) return;
        var oldest = Lru.First.Value;
        Lru.RemoveFirst();
        LruNodes.Remove(oldest);
        Cache.Remove(oldest);
    }
}
