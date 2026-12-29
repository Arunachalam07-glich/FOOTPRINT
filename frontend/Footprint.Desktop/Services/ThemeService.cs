using System.Globalization;
using System.IO;
using System.Text.RegularExpressions;
using System.Windows;
using System.Windows.Media;

namespace Footprint.Desktop.Services;

/// <summary>Complete color and shape palette for one theme.</summary>
public sealed class ThemePalette
{
    public required string Id { get; init; }
    public required string Name { get; init; }
    public bool Dark { get; init; } = true;
    public required Color Background { get; init; }
    public required Color Background2 { get; init; }
    public required Color Sidebar { get; init; }
    public required Color Card { get; init; }
    public required Color Card2 { get; init; }
    public required Color Border { get; init; }
    public required Color Text { get; init; }
    public required Color TextMuted { get; init; }
    public required Color Accent { get; init; }
    public required Color Memory { get; init; }
    public required Color History { get; init; }
    public required Color Warning { get; init; }
    public required Color Critical { get; init; }
    public double Radius { get; init; } = 18;
    /// <summary>Card opacity (0.30 - 1.0). Lower values let the native backdrop show through.</summary>
    public double Glass { get; init; } = 0.86;
    public int AnimationMs { get; init; } = 200;
    public bool ReducedMotion { get; init; }
    public string Backdrop { get; init; } = "auto";
}

/// <summary>Existing theme.toml preference (shared with the Slint UI).</summary>
public sealed class ThemePreferences
{
    public string Active { get; set; } = "midnight";
    public string? BackdropOverride { get; set; }
    public bool MinimizeToTray { get; set; }

    /// <summary>
    /// The WPF prototype renders the six built-in themes. A custom Slint theme
    /// stays in theme.toml untouched and is displayed with the default palette
    /// until the user selects another theme here.
    /// </summary>
    public bool ActiveIsCustom => Active.Equals("custom", StringComparison.OrdinalIgnoreCase);
}

public static partial class ThemeService
{
    public const string DefaultId = "midnight";

    private static Color C(string hex) => (Color)ColorConverter.ConvertFromString(hex)!;

    private static readonly List<ThemePalette> PaletteList = new()
    {
        new ThemePalette
        {
            Id = "midnight", Name = "Midnight Glass", Dark = true,
            Background = C("#101114"), Background2 = C("#0C0D10"), Sidebar = C("#131518"),
            Card = C("#181B20"), Card2 = C("#14161A"), Border = C("#292D34"),
            Text = C("#F2F4F8"), TextMuted = C("#9399A5"),
            Accent = C("#21D6A0"), Memory = C("#75CFFF"), History = C("#B68AF5"),
            Warning = C("#F5B65B"), Critical = C("#F06464"),
            Radius = 18, Glass = 0.88,
        },
        new ThemePalette
        {
            Id = "aurora", Name = "Aurora", Dark = true,
            Background = C("#0B1418"), Background2 = C("#081013"), Sidebar = C("#0E181D"),
            Card = C("#122026"), Card2 = C("#0E1A1F"), Border = C("#1F343C"),
            Text = C("#EAF6F8"), TextMuted = C("#8FA9B3"),
            Accent = C("#34E0B0"), Memory = C("#6ED6FF"), History = C("#9B8CFF"),
            Warning = C("#F5C15B"), Critical = C("#F06464"),
            Radius = 18, Glass = 0.86,
        },
        new ThemePalette
        {
            Id = "obsidian", Name = "Obsidian", Dark = true,
            Background = C("#0A0A0C"), Background2 = C("#08080A"), Sidebar = C("#0E0E11"),
            Card = C("#131317"), Card2 = C("#101014"), Border = C("#26262C"),
            Text = C("#F4F4F5"), TextMuted = C("#9A9AA4"),
            Accent = C("#E4E4E7"), Memory = C("#A1A1AA"), History = C("#D4D4D8"),
            Warning = C("#F5B65B"), Critical = C("#F06464"),
            Radius = 16, Glass = 0.9,
        },
        new ThemePalette
        {
            Id = "nebula", Name = "Nebula", Dark = true,
            Background = C("#100B1B"), Background2 = C("#0C0815"), Sidebar = C("#140F22"),
            Card = C("#1A142A"), Card2 = C("#151022"), Border = C("#2E2545"),
            Text = C("#F3EEFF"), TextMuted = C("#A79BC4"),
            Accent = C("#B18CFF"), Memory = C("#7DD3FC"), History = C("#F0ABFC"),
            Warning = C("#F5B65B"), Critical = C("#F06464"),
            Radius = 20, Glass = 0.86,
        },
        new ThemePalette
        {
            Id = "frost", Name = "Frost", Dark = false,
            Background = C("#E9EEF5"), Background2 = C("#DDE5F0"), Sidebar = C("#F4F7FB"),
            Card = C("#FFFFFF"), Card2 = C("#F7F9FC"), Border = C("#D5DDE8"),
            Text = C("#101827"), TextMuted = C("#5C6B82"),
            Accent = C("#0FA97D"), Memory = C("#2E8BD6"), History = C("#7C5CE0"),
            Warning = C("#C97A12"), Critical = C("#D64545"),
            Radius = 18, Glass = 0.94,
        },
        new ThemePalette
        {
            Id = "ember", Name = "Ember", Dark = true,
            Background = C("#150D09"), Background2 = C("#110A07"), Sidebar = C("#1A110C"),
            Card = C("#211610"), Card2 = C("#1B120D"), Border = C("#3A2A20"),
            Text = C("#FFF1E6"), TextMuted = C("#B09A8A"),
            Accent = C("#FF8A3D"), Memory = C("#FFC46B"), History = C("#FF6B8B"),
            Warning = C("#F5B65B"), Critical = C("#F06464"),
            Radius = 18, Glass = 0.88,
        },
    };

    public static IReadOnlyList<ThemePalette> Palettes => PaletteList;

    public static ThemePalette Resolve(string? id)
    {
        if (string.IsNullOrWhiteSpace(id))
        {
            return PaletteList[0];
        }
        return PaletteList.FirstOrDefault(p => p.Id.Equals(id, StringComparison.OrdinalIgnoreCase))
               ?? PaletteList[0];
    }

    public static string ThemeTomlPath => Path.Combine(SettingsService.ConfigDir, "theme.toml");

    private static readonly Regex ActiveRegexValue =
        new(@"^\s*active\s*=\s*""([^""]*)""", RegexOptions.Multiline);
    private static readonly Regex BackdropRegexValue =
        new(@"^\s*backdrop_override\s*=\s*""([^""]*)""", RegexOptions.Multiline);
    private static readonly Regex TrayRegexValue =
        new(@"^\s*minimize_to_tray\s*=\s*(true|false)", RegexOptions.Multiline);

    private static Regex ActiveRegex() => ActiveRegexValue;
    private static Regex BackdropRegex() => BackdropRegexValue;
    private static Regex TrayRegex() => TrayRegexValue;

    public static ThemePreferences LoadPreferences()
    {
        var prefs = new ThemePreferences();
        try
        {
            if (!File.Exists(ThemeTomlPath))
            {
                return prefs;
            }
            var text = File.ReadAllText(ThemeTomlPath);
            var root = RootSection(text);
            var active = ActiveRegex().Match(root);
            if (active.Success && !string.IsNullOrWhiteSpace(active.Groups[1].Value))
            {
                prefs.Active = active.Groups[1].Value.Trim();
            }
            var backdrop = BackdropRegex().Match(root);
            if (backdrop.Success)
            {
                prefs.BackdropOverride = backdrop.Groups[1].Value.Trim();
            }
            var tray = TrayRegex().Match(root);
            if (tray.Success)
            {
                prefs.MinimizeToTray = tray.Groups[1].Value == "true";
            }
        }
        catch
        {
            // Unreadable theme.toml falls back to defaults without modifying it.
        }
        return prefs;
    }

    /// <summary>Root keys of theme.toml, before the first [section] header.</summary>
    private static string RootSection(string text)
    {
        var idx = text.IndexOf("\n[", StringComparison.Ordinal);
        if (text.StartsWith('['))
        {
            return "";
        }
        return idx >= 0 ? text[..idx] : text;
    }

    /// <summary>
    /// Update only the root `active` key in theme.toml. Custom themes, backdrop
    /// overrides and all other keys are preserved exactly.
    /// </summary>
    public static bool SaveActive(string themeId)
    {
        try
        {
            Directory.CreateDirectory(SettingsService.ConfigDir);
            var text = File.Exists(ThemeTomlPath) ? File.ReadAllText(ThemeTomlPath) : "";
            var newline = text.Contains("\r\n") ? "\r\n" : "\n";
            if (string.IsNullOrWhiteSpace(text))
            {
                text = $"version = 1{newline}active = \"{themeId}\"{newline}";
                File.WriteAllText(ThemeTomlPath, text);
                return true;
            }
            var sectionStart = text.IndexOf("\n[", StringComparison.Ordinal);
            if (sectionStart < 0 && text.StartsWith('['))
            {
                sectionStart = 0;
            }
            var head = sectionStart >= 0 ? text[..sectionStart] : text;
            var tail = sectionStart >= 0 ? text[sectionStart..] : "";
            var match = ActiveRegex().Match(head);
            if (match.Success)
            {
                var replaced = ActiveRegex().Replace(head, $"active = \"{themeId}\"", 1);
                text = replaced + tail;
            }
            else
            {
                if (head.Length > 0 && !head.EndsWith('\n'))
                {
                    head += newline;
                }
                text = head + $"active = \"{themeId}\"{newline}" + tail;
            }
            File.WriteAllText(ThemeTomlPath, text);
            return true;
        }
        catch
        {
            return false;
        }
    }

    public static string BackdropChoice(ThemePreferences prefs, ThemePalette palette)
    {
        if (!string.IsNullOrWhiteSpace(prefs.BackdropOverride) &&
            prefs.BackdropOverride is "auto" or "mica" or "acrylic" or "off")
        {
            return prefs.BackdropOverride;
        }
        return palette.Backdrop;
    }

    private static Color WithAlpha(Color c, double alpha)
    {
        var a = (byte)Math.Round(Math.Clamp(alpha, 0, 1) * 255);
        return Color.FromArgb(a, c.R, c.G, c.B);
    }

    private static Color Mix(Color a, Color b, double t)
    {
        t = Math.Clamp(t, 0, 1);
        byte F(byte x, byte y) => (byte)Math.Round(x + (y - x) * t);
        return Color.FromArgb(F(a.A, b.A), F(a.R, b.R), F(a.G, b.G), F(a.B, b.B));
    }

    private static SolidColorBrush Brush(Color c)
    {
        var b = new SolidColorBrush(c);
        b.Freeze();
        return b;
    }

    /// <summary>Push a palette into the application resource dictionary.</summary>
    public static void Apply(ThemePalette p, bool backdropNative)
    {
        var res = Application.Current.Resources;
        var dark = p.Dark;

        // Window background is slightly translucent when a native backdrop is active,
        // so the Mica/Acrylic material shows through the layered surfaces.
        var windowAlpha = backdropNative ? Math.Clamp(p.Glass, 0.55, 0.94) : 1.0;

        res["BrushWindowBg"] = Brush(WithAlpha(p.Background, windowAlpha));
        res["BrushBg"] = Brush(p.Background);
        res["BrushBg2"] = Brush(p.Background2);
        res["BrushSidebar"] = Brush(WithAlpha(p.Sidebar, backdropNative ? Math.Clamp(p.Glass + 0.04, 0.6, 0.97) : 0.98));
        res["BrushCard"] = Brush(WithAlpha(p.Card, backdropNative ? Math.Clamp(p.Glass, 0.6, 0.97) : 1.0));
        res["BrushCard2"] = Brush(WithAlpha(p.Card2, backdropNative ? Math.Clamp(p.Glass, 0.6, 0.97) : 1.0));
        res["BrushCardGlass"] = Brush(WithAlpha(p.Card, 0.82));
        res["BrushCardGlow"] = new LinearGradientBrush(
            Color.FromArgb((byte)(dark ? 26 : 18), p.Text.R, p.Text.G, p.Text.B),
            Color.FromArgb(0, p.Text.R, p.Text.G, p.Text.B),
            new Point(0, 0), new Point(0.9, 1)) { };
        res["BrushCardBorderHighlight"] = new LinearGradientBrush(
            WithAlpha(p.Text, dark ? 0.16 : 0.35),
            WithAlpha(p.Text, 0.02),
            new Point(0, 0), new Point(1, 1));
        res["BrushBorder"] = Brush(WithAlpha(p.Border, 0.95));
        res["BrushBorderSoft"] = Brush(WithAlpha(p.Border, 0.55));
        res["BrushText"] = Brush(p.Text);
        res["BrushText2"] = Brush(p.TextMuted);
        res["BrushText3"] = Brush(WithAlpha(p.TextMuted, 0.62));
        res["BrushAccent"] = Brush(p.Accent);
        res["BrushAccentHover"] = Brush(Mix(p.Accent, Colors.White, 0.18));
        res["BrushAccentSoft"] = Brush(WithAlpha(p.Accent, dark ? 0.16 : 0.14));
        res["BrushAccentBorder"] = Brush(WithAlpha(p.Accent, 0.38));
        res["BrushAccentText"] = Brush(p.Dark || Luminance(p.Accent) < 0.6 ? Color.FromRgb(8, 16, 14) : Colors.White);
        res["BrushAccentGrad"] = new LinearGradientBrush(p.Accent, Mix(p.Accent, p.Memory, 0.45), new Point(0, 0), new Point(1, 1));
        res["BrushMemory"] = Brush(p.Memory);
        res["BrushMemorySoft"] = Brush(WithAlpha(p.Memory, 0.16));
        res["BrushHistory"] = Brush(p.History);
        res["BrushHistorySoft"] = Brush(WithAlpha(p.History, 0.16));
        res["BrushWarning"] = Brush(p.Warning);
        res["BrushWarningSoft"] = Brush(WithAlpha(p.Warning, 0.15));
        res["BrushCritical"] = Brush(p.Critical);
        res["BrushCriticalSoft"] = Brush(WithAlpha(p.Critical, 0.15));
        res["BrushSuccess"] = Brush(p.Accent);
        res["BrushSuccessSoft"] = Brush(WithAlpha(p.Accent, 0.15));
        res["BrushTrack"] = Brush(WithAlpha(p.Text, dark ? 0.09 : 0.08));
        res["BrushHover"] = Brush(WithAlpha(p.Text, dark ? 0.06 : 0.055));
        res["BrushPressed"] = Brush(WithAlpha(p.Text, dark ? 0.10 : 0.09));
        res["BrushInput"] = Brush(Mix(p.Card, p.Text, dark ? 0.05 : 0.03));
        res["BrushDivider"] = Brush(WithAlpha(p.Border, 0.6));
        res["BrushOverlay"] = Brush(Color.FromArgb(150, 4, 5, 7));
        res["BrushShadow"] = Brush(Color.FromArgb((byte)(dark ? 90 : 40), 0, 0, 0));

        // Chart gradient fills derived from the current accent.
        res["BrushChartFill"] = new LinearGradientBrush
        {
            StartPoint = new Point(0, 0),
            EndPoint = new Point(0, 1),
            GradientStops = new GradientStopCollection
            {
                new GradientStop(WithAlpha(p.History, 0.34), 0),
                new GradientStop(WithAlpha(p.History, 0.10), 0.55),
                new GradientStop(WithAlpha(p.History, 0.0), 1),
            },
        };
        res["BrushGaugeGrad"] = new LinearGradientBrush(p.Accent, p.Memory, new Point(0, 0), new Point(1, 1));
        res["BrushAcrylicCard"] = Brush(WithAlpha(Mix(p.Card, p.Text, 0.02), 0.72));

        res["CardRadius"] = new CornerRadius(p.Radius);
        res["SidebarRadius"] = new CornerRadius(p.Radius + 4);
        res["ControlRadius"] = new CornerRadius(Math.Max(8, p.Radius - 4));
        res["SmallRadius"] = new CornerRadius(Math.Max(6, p.Radius - 8));
        res["PillRadius"] = new CornerRadius(999);

        res["DoubleCardBorder"] = 1.0;
        res["ChartAccent"] = Brush(p.History);
    }

    private static double Luminance(Color c) => (0.2126 * c.R + 0.7152 * c.G + 0.0722 * c.B) / 255.0;

    public static string FormatHex(Color c) => $"#{c.R:X2}{c.G:X2}{c.B:X2}";

    public static string ThemeLabel(string id)
    {
        if (id.Equals("custom", StringComparison.OrdinalIgnoreCase))
        {
            return "Custom (Slint)";
        }
        return Resolve(id).Name;
    }

    public static string Invariant(double v, string fmt = "0.0") =>
        v.ToString(fmt, CultureInfo.InvariantCulture);
}
