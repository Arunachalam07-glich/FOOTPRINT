using System.Runtime.InteropServices;

namespace Footprint.Desktop.Interop;

/// <summary>
/// Native Windows composition helpers. All calls are cosmetic DWM attributes
/// with a safe opaque fallback when the OS does not support them.
/// </summary>
internal static class Dwm
{
    private const int DWMWA_USE_IMMERSIVE_DARK_MODE = 20;
    private const int DWMWA_WINDOW_CORNER_PREFERENCE = 33;
    private const int DWMWA_SYSTEMBACKDROP_TYPE = 38;

    private const int DWMWCP_ROUND = 2;
    private const int DWMSBT_NONE = 1;
    private const int DWMSBT_MAINWINDOW = 2; // Mica
    private const int DWMSBT_TRANSIENTWINDOW = 3; // Acrylic

    [StructLayout(LayoutKind.Sequential)]
    private struct MARGINS
    {
        public int Left;
        public int Right;
        public int Top;
        public int Bottom;
    }

    [DllImport("dwmapi.dll")]
    private static extern int DwmSetWindowAttribute(IntPtr hwnd, int attribute, ref int value, int size);

    [DllImport("dwmapi.dll")]
    private static extern int DwmExtendFrameIntoClientArea(IntPtr hwnd, ref MARGINS margins);

    [DllImport("dwmapi.dll")]
    private static extern int DwmIsCompositionEnabled(out bool enabled);

    public sealed record BackdropResult(bool Native, string Kind, string Label);

    /// <summary>Read the installed Windows build number (0 when unknown).</summary>
    public static int WindowsBuild
    {
        get
        {
            try
            {
                return Environment.OSVersion.Version.Build;
            }
            catch
            {
                return 0;
            }
        }
    }

    public static bool IsWindows11 => WindowsBuild >= 22000;

    public static bool CompositionEnabled
    {
        get
        {
            try
            {
                return DwmIsCompositionEnabled(out var enabled) == 0 && enabled;
            }
            catch
            {
                return false;
            }
        }
    }

    /// <summary>
    /// Apply the requested backdrop to a window. `choice` is one of
    /// auto | mica | acrylic | off. Returns what was actually applied.
    /// </summary>
    public static BackdropResult Apply(IntPtr hwnd, bool dark, string choice, bool rounded)
    {
        if (hwnd == IntPtr.Zero)
        {
            return new BackdropResult(false, "opaque", "Opaque (window not ready)");
        }

        // Cosmetic attributes; ignore failures on older builds.
        var darkMode = dark ? 1 : 0;
        _ = DwmSetWindowAttribute(hwnd, DWMWA_USE_IMMERSIVE_DARK_MODE, ref darkMode, sizeof(int));
        if (rounded && IsWindows11)
        {
            var pref = DWMWCP_ROUND;
            _ = DwmSetWindowAttribute(hwnd, DWMWA_WINDOW_CORNER_PREFERENCE, ref pref, sizeof(int));
        }

        var wantMica = choice is "auto" or "mica";
        var wantAcrylic = choice == "acrylic";

        if (choice != "off" && IsWindows11 && CompositionEnabled && (wantMica || wantAcrylic))
        {
            var backdrop = wantAcrylic ? DWMSBT_TRANSIENTWINDOW : DWMSBT_MAINWINDOW;
            var hr = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, ref backdrop, sizeof(int));
            if (hr == 0)
            {
                // Extend the DWM frame over the whole client area so the backdrop shows.
                var margins = new MARGINS { Left = -1, Right = -1, Top = -1, Bottom = -1 };
                var hr2 = DwmExtendFrameIntoClientArea(hwnd, ref margins);
                if (hr2 == 0)
                {
                    return new BackdropResult(
                        true,
                        wantAcrylic ? "acrylic" : "mica",
                        wantAcrylic ? "Acrylic backdrop" : "Mica backdrop");
                }
            }
        }

        // Opaque fallback: remove any system backdrop and reset the frame.
        var none = DWMSBT_NONE;
        _ = DwmSetWindowAttribute(hwnd, DWMWA_SYSTEMBACKDROP_TYPE, ref none, sizeof(int));
        var zero = new MARGINS();
        _ = DwmExtendFrameIntoClientArea(hwnd, ref zero);
        var label = choice switch
        {
            "off" => "Opaque (backdrop off)",
            "mica" => "Opaque (Mica not available on this build)",
            "acrylic" => "Opaque (Acrylic not available on this build)",
            _ => "Opaque",
        };
        return new BackdropResult(false, "opaque", label);
    }
}
