using Footprint.Desktop.Services;

namespace Footprint.Desktop.ViewModels;

public static class ThemeList
{
    public static IReadOnlyList<ThemePalette> Palettes => ThemeService.Palettes;
}
