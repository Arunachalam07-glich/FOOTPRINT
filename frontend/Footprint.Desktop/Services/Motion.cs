namespace Footprint.Desktop.Services;

/// <summary>
/// Global animation policy. All code-driven animations ask this class for their
/// duration, so reduced motion or "animations off" disables them everywhere.
/// </summary>
public static class Motion
{
    public static bool Enabled { get; set; } = true;
    public static int BaseMs { get; set; } = 200;

    /// <summary>Scale relative to the 200 ms reference duration.</summary>
    public static double Scale => Math.Clamp(BaseMs / 200.0, 0.0, 4.0);

    public static TimeSpan Duration(double referenceMs)
    {
        if (!Enabled)
        {
            return TimeSpan.Zero;
        }
        return TimeSpan.FromMilliseconds(Math.Max(1, referenceMs * Scale));
    }

    public static void Configure(bool reducedMotion, int animationMs)
    {
        Enabled = !reducedMotion;
        BaseMs = Math.Clamp(animationMs, 0, 1000);
    }
}
