using System.IO;
using System.Windows;
using System.Windows.Interop;
using System.Windows.Media;
using System.Windows.Threading;
using Footprint.Desktop.Interop;
using Footprint.Desktop.Services;
using Footprint.Desktop.ViewModels;

namespace Footprint.Desktop;

public partial class App : Application
{
    public MainViewModel? ViewModel { get; private set; }
    public AgentClient? Agent { get; private set; }

    protected override void OnStartup(StartupEventArgs e)
    {
        base.OnStartup(e);
        DispatcherUnhandledException += (_, args) =>
        {
            WriteStartupError(args.Exception);
            MessageBox.Show(args.Exception.ToString(), "FOOTPRINT", MessageBoxButton.OK, MessageBoxImage.Error);
            args.Handled = true;
            Shutdown(1);
        };
        AppDomain.CurrentDomain.UnhandledException += (_, args) =>
        {
            if (args.ExceptionObject is Exception ex)
            {
                WriteStartupError(ex);
            }
        };
        TaskScheduler.UnobservedTaskException += (_, args) =>
        {
            WriteStartupError(args.Exception);
            args.SetObserved();
        };

        try
        {

        var settings = SettingsService.Load();
        var agent = new AgentClient { BackgroundMonitoring = settings.BackgroundMonitoring };
        var vm = new MainViewModel(agent, settings);
        Agent = agent;
        ViewModel = vm;

        var themePrefs = ThemeService.LoadPreferences();
        var theme = settings.BackgroundMonitoring
            ? ThemeService.Resolve(themePrefs.Active)
            : ThemeService.Resolve(themePrefs.Active);
        vm.CurrentTheme = theme;
        vm.ThemeId = theme.Id;
        ThemeService.Apply(theme, false);

        var window = new MainWindow { DataContext = vm };
        vm.SetWindowHandle(new WindowInteropHelper(window).Handle);
        MainWindow = window;
        window.Show();

        // Apply the native backdrop once the HWND exists.
        var timer = new DispatcherTimer { Interval = TimeSpan.FromMilliseconds(300) };
        timer.Tick += (_, _) =>
        {
            timer.Stop();
            var hwnd = new WindowInteropHelper(window).Handle;
            vm.SetWindowHandle(hwnd);
            var backdrop = ThemeService.BackdropChoice(themePrefs, theme);
            var result = Dwm.Apply(hwnd, theme.Dark, backdrop, true);
            ThemeService.Apply(theme, result.Native);
            vm.LoadingMessage = "Connecting to the monitoring agent...";
        };
        timer.Start();

        _ = Task.Run(async () =>
        {
            try
            {
                await agent.StartAsync();
            }
            catch (Exception ex)
            {
                WriteStartupError(ex);
                // The view model reflects connection failures through ConnectionChanged.
            }
        });
        }
        catch (Exception ex)
        {
            WriteStartupError(ex);
            MessageBox.Show(ex.ToString(), "FOOTPRINT", MessageBoxButton.OK, MessageBoxImage.Error);
            Shutdown(1);
        }
    }

    private static void WriteStartupError(Exception ex)
    {
        try
        {
            var dir = AppContext.BaseDirectory;
            var path = Path.Combine(dir, "footprint-desktop-startup-error.txt");
            File.WriteAllText(path, $"{DateTime.Now:O}{Environment.NewLine}{ex}{Environment.NewLine}");
        }
        catch
        {
            // Best effort diagnostics only.
        }
    }

    private static bool DwmInteropApply(IntPtr hwnd, ThemePalette theme, string backdrop)
    {
        var result = Footprint.Desktop.Interop.Dwm.Apply(hwnd, theme.Dark, backdrop, true);
        return result.Native;
    }

    protected override async void OnExit(ExitEventArgs e)
    {
        if (Agent is not null)
        {
            await Agent.DisposeAsync();
        }
        base.OnExit(e);
    }
}
