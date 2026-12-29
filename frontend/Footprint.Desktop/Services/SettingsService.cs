using System.IO;
using System.Text.Json;

namespace Footprint.Desktop.Services;

/// <summary>Desktop-only working preferences. Stored separately from the Rust config.</summary>
public sealed class DesktopSettings
{
    public bool Notifications { get; set; } = true;
    public bool ReducedMotion { get; set; }
    public int AnimationMs { get; set; } = 200;
    public bool BackgroundMonitoring { get; set; }
}

public static class SettingsService
{
    private static readonly JsonSerializerOptions JsonOptions = new()
    {
        WriteIndented = true,
        PropertyNameCaseInsensitive = true,
    };

    public static string ConfigDir =>
        Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), "FOOTPRINT");

    public static string SettingsPath => Path.Combine(ConfigDir, "desktop-ui.json");

    public static DesktopSettings Load()
    {
        try
        {
            if (File.Exists(SettingsPath))
            {
                var text = File.ReadAllText(SettingsPath);
                var loaded = JsonSerializer.Deserialize<DesktopSettings>(text, JsonOptions);
                if (loaded is not null)
                {
                    loaded.AnimationMs = Math.Clamp(loaded.AnimationMs, 0, 1000);
                    return loaded;
                }
            }
        }
        catch
        {
            // Corrupt or unreadable preferences fall back to defaults.
        }
        return new DesktopSettings();
    }

    public static bool Save(DesktopSettings settings)
    {
        try
        {
            Directory.CreateDirectory(ConfigDir);
            File.WriteAllText(SettingsPath, JsonSerializer.Serialize(settings, JsonOptions));
            return true;
        }
        catch
        {
            return false;
        }
    }
}
