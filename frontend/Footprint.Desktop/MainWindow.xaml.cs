using System.Windows;
using System.Windows.Interop;
using Footprint.Desktop.Controls;
using Footprint.Desktop.ViewModels;

namespace Footprint.Desktop;

public partial class MainWindow : Window
{
    public MainWindow()
    {
        InitializeComponent();
        Loaded += (_, _) =>
        {
            if (DataContext is MainViewModel vm)
            {
                vm.SetWindowHandle(new WindowInteropHelper(this).Handle);
                ThemeSelectorControl.SetSelected(vm.ThemeId);
            }
        };
        StateChanged += (_, _) => UpdateMaxButton();
    }

    private void UpdateMaxButton()
    {
        MaxButton.Content = WindowState == WindowState.Maximized ? "❐" : "□";
    }

    private void Minimize_Click(object sender, RoutedEventArgs e) => WindowState = WindowState.Minimized;

    private void Maximize_Click(object sender, RoutedEventArgs e) =>
        WindowState = WindowState == WindowState.Maximized ? WindowState.Normal : WindowState.Maximized;

    private void Close_Click(object sender, RoutedEventArgs e) => Close();

    private void ThemeSelector_ThemeSelected(object? sender, string id)
    {
        if (DataContext is MainViewModel vm)
        {
            vm.ChangeThemeCommand.Execute(id);
            ThemeSelectorControl.SetSelected(id);
        }
    }
}