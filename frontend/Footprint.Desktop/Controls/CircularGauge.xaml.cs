using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;

namespace Footprint.Desktop.Controls;

public partial class CircularGauge : UserControl
{
    public static readonly DependencyProperty ValueProperty =
        DependencyProperty.Register(nameof(Value), typeof(int), typeof(CircularGauge),
            new PropertyMetadata(0, (d, _) => ((CircularGauge)d).Update()));
    public static readonly DependencyProperty LabelProperty =
        DependencyProperty.Register(nameof(Label), typeof(string), typeof(CircularGauge),
            new PropertyMetadata("", (d, _) => ((CircularGauge)d).Update()));

    public int Value { get => (int)GetValue(ValueProperty); set => SetValue(ValueProperty, value); }
    public string Label { get => (string)GetValue(LabelProperty); set => SetValue(LabelProperty, value); }

    public CircularGauge()
    {
        InitializeComponent();
        SizeChanged += (_, _) => Update();
        Update();
    }

    private void Update()
    {
        if (ValueText is null) return;
        var v = Math.Clamp(Value, 0, 100);
        ValueText.Text = v.ToString();
        LabelText.Text = Label;
        var size = Math.Min(ActualWidth > 0 ? ActualWidth : 104, ActualHeight > 0 ? ActualHeight : 104);
        var r = size / 2 - 6;
        var center = new Point(size / 2, size / 2);
        var start = new Point(center.X, center.Y - r);
        var angle = v / 100.0 * 360.0;
        if (angle >= 359.99) angle = 359.99;
        var rad = (angle - 90) * Math.PI / 180.0;
        var end = new Point(center.X + r * Math.Cos(rad), center.Y + r * Math.Sin(rad));
        var largeArc = angle > 180 ? 1 : 0;
        var figure = new PathFigure { StartPoint = start, IsClosed = false };
        figure.Segments.Add(new ArcSegment(end, new Size(r, r), 0, largeArc == 1, SweepDirection.Clockwise, true));
        Arc.Data = new PathGeometry(new[] { figure });
    }
}
