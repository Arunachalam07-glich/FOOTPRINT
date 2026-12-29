using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Media.Animation;
using Footprint.Desktop.Services;

namespace Footprint.Desktop.Controls;

public partial class ToggleSwitch : UserControl
{
    public static readonly DependencyProperty IsCheckedProperty =
        DependencyProperty.Register(nameof(IsChecked), typeof(bool), typeof(ToggleSwitch),
            new PropertyMetadata(false, (d, e) => ((ToggleSwitch)d).UpdateVisual((bool)e.NewValue)));

    public bool IsChecked { get => (bool)GetValue(IsCheckedProperty); set => SetValue(IsCheckedProperty, value); }
    public event EventHandler? Toggled;

    public ToggleSwitch()
    {
        InitializeComponent();
        UpdateVisual(IsChecked);
    }

    private void Track_Click(object sender, System.Windows.Input.MouseButtonEventArgs e)
    {
        IsChecked = !IsChecked;
        Toggled?.Invoke(this, EventArgs.Empty);
    }

    private void UpdateVisual(bool on)
    {
        if (Track is null) return;
        Track.Background = on
            ? (Brush)Application.Current.Resources["BrushAccent"]
            : (Brush)Application.Current.Resources["BrushTrack"];
        var target = on ? 23.0 : 3.0;
        var current = Knob.Margin.Left;
        var anim = new ThicknessAnimation(
            new Thickness(current, 0, 0, 0),
            new Thickness(target, 0, 0, 0),
            Motion.Duration(160))
        {
            EasingFunction = new QuadraticEase { EasingMode = EasingMode.EaseOut },
        };
        Knob.BeginAnimation(MarginProperty, anim);
    }
}
