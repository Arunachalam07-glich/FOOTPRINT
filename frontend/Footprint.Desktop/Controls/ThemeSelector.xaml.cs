using System.Windows;
using System.Windows.Controls;
using Footprint.Desktop.Services;
using Footprint.Desktop.ViewModels;

namespace Footprint.Desktop.Controls;

public partial class ThemeSelector : UserControl
{
    public event EventHandler<string>? ThemeSelected;

    public ThemeSelector()
    {
        InitializeComponent();
        List.ItemsSource = ThemeList.Palettes;
    }

    public void SetSelected(string id)
    {
        var palette = ThemeService.Resolve(id);
        SelectedText.Text = palette.Name;
        List.SelectedItem = palette;
    }

    private void Toggle_Click(object sender, RoutedEventArgs e)
    {
        Popup.IsOpen = !Popup.IsOpen;
    }

    private void List_SelectionChanged(object sender, SelectionChangedEventArgs e)
    {
        if (List.SelectedItem is ThemePalette palette)
        {
            SelectedText.Text = palette.Name;
            Popup.IsOpen = false;
            ThemeSelected?.Invoke(this, palette.Id);
        }
    }
}