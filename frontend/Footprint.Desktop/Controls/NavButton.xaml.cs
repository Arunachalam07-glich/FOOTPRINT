using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using Footprint.Desktop.ViewModels;

namespace Footprint.Desktop.Controls;

public partial class NavButton : Button
{
    public static readonly DependencyProperty NavIdProperty =
        DependencyProperty.Register(nameof(NavId), typeof(string), typeof(NavButton), new PropertyMetadata(""));
    public static readonly DependencyProperty IconProperty =
        DependencyProperty.Register(nameof(Icon), typeof(Geometry), typeof(NavButton), new PropertyMetadata(null));
    public static readonly DependencyProperty NavTextProperty =
        DependencyProperty.Register(nameof(NavText), typeof(string), typeof(NavButton), new PropertyMetadata(""));
    public static readonly DependencyProperty IsSelectedProperty =
        DependencyProperty.Register(nameof(IsSelected), typeof(bool), typeof(NavButton), new PropertyMetadata(false));

    public string NavId { get => (string)GetValue(NavIdProperty); set => SetValue(NavIdProperty, value); }
    public Geometry? Icon { get => (Geometry?)GetValue(IconProperty); set => SetValue(IconProperty, value); }
    public string NavText { get => (string)GetValue(NavTextProperty); set => SetValue(NavTextProperty, value); }
    public bool IsSelected { get => (bool)GetValue(IsSelectedProperty); set => SetValue(IsSelectedProperty, value); }

    public NavButton()
    {
        InitializeComponent();
        DataContextChanged += OnDataContextChanged;
    }

    private void OnDataContextChanged(object sender, DependencyPropertyChangedEventArgs e)
    {
        if (e.OldValue is System.ComponentModel.INotifyPropertyChanged oldVm)
        {
            oldVm.PropertyChanged -= OnVmPropertyChanged;
        }
        if (e.NewValue is System.ComponentModel.INotifyPropertyChanged newVm)
        {
            newVm.PropertyChanged += OnVmPropertyChanged;
            UpdateSelected();
        }
    }

    private void OnVmPropertyChanged(object? sender, System.ComponentModel.PropertyChangedEventArgs e)
    {
        if (e.PropertyName == "SelectedNav")
        {
            UpdateSelected();
        }
    }

    private void UpdateSelected()
    {
        if (DataContext is ViewModels.MainViewModel vm)
        {
            IsSelected = string.Equals(vm.SelectedNav, NavId, StringComparison.Ordinal);
        }
    }

    protected override void OnPropertyChanged(DependencyPropertyChangedEventArgs e)
    {
        base.OnPropertyChanged(e);
        if (e.Property.Name == nameof(NavId))
        {
            UpdateSelected();
        }
    }
}