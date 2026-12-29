using System.Globalization;
using System.Windows;
using System.Windows.Data;
using Footprint.Desktop.Services;
using Footprint.Desktop.ViewModels;

namespace Footprint.Desktop;

public sealed class BoolToVisibilityConverter : IValueConverter
{
    public object Convert(object value, Type targetType, object parameter, CultureInfo culture) =>
        value is true ? Visibility.Visible : Visibility.Collapsed;
    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture) =>
        value is Visibility.Visible;
}

public sealed class StringEqualsConverter : IMultiValueConverter
{
    public object Convert(object[] values, Type targetType, object parameter, CultureInfo culture)
    {
        if (values is null || values.Length < 2)
        {
            return 0.0;
        }
        var a = values[0]?.ToString();
        var b = values[1]?.ToString();
        var equal = string.Equals(a, b, StringComparison.Ordinal);
        if (targetType == typeof(bool))
        {
            return equal;
        }
        return equal ? 1.0 : 0.0;
    }

    public object[] ConvertBack(object value, Type[] targetTypes, object parameter, CultureInfo culture) =>
        throw new NotSupportedException();
}

public sealed class NavSelectedForegroundConverter : IMultiValueConverter
{
    public object Convert(object[] values, Type targetType, object parameter, CultureInfo culture)
    {
        var equal = values is { Length: >= 2 } &&
                    string.Equals(values[0]?.ToString(), values[1]?.ToString(), StringComparison.Ordinal);
        var key = equal ? "BrushText" : "BrushText2";
        return Application.Current.Resources[key];
    }

    public object[] ConvertBack(object value, Type[] targetTypes, object parameter, CultureInfo culture) =>
        throw new NotSupportedException();
}

public sealed class ConnectionStateToVisibilityConverter : IValueConverter
{
    public object Convert(object value, Type targetType, object parameter, CultureInfo culture) =>
        value is ConnectionState.Unavailable ? Visibility.Visible : Visibility.Collapsed;
    public object ConvertBack(object value, Type targetType, object parameter, CultureInfo culture) =>
        throw new NotSupportedException();
}
