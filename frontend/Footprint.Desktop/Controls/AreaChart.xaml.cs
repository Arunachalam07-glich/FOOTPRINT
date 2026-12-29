using System.Linq;
using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;

namespace Footprint.Desktop.Controls;

public partial class AreaChart : UserControl
{
    public static readonly DependencyProperty SamplesProperty =
        DependencyProperty.Register(nameof(Samples), typeof(IEnumerable<double>), typeof(AreaChart),
            new PropertyMetadata(null, (d, _) => ((AreaChart)d).Render()));

    public IEnumerable<double>? Samples { get => (IEnumerable<double>?)GetValue(SamplesProperty); set => SetValue(SamplesProperty, value); }

    public AreaChart()
    {
        InitializeComponent();
        SizeChanged += (_, _) => Render();
    }

    private void Render()
    {
        if (FillPath is null || LinePath is null) return;
        var samples = (Samples ?? Enumerable.Empty<double>()).ToList();
        if (samples.Count < 2)
        {
            FillPath.Data = null;
            LinePath.Data = null;
            return;
        }
        var w = ActualWidth > 0 ? ActualWidth : Width;
        var h = ActualHeight > 0 ? ActualHeight : 120;
        if (w <= 0) w = 300;
        if (h <= 0) h = 120;
        var min = samples.Min();
        var max = samples.Max();
        var span = Math.Max(1, max - min);
        var step = w / (samples.Count - 1);
        var points = samples.Select((v, i) => new Point(i * step, h - ((v - min) / span) * (h - 10) - 5)).ToList();
        var line = new PathFigure { StartPoint = points[0], IsClosed = false };
        for (var i = 0; i < points.Count - 1; i++)
        {
            var p0 = i > 0 ? points[i - 1] : points[i];
            var p1 = points[i];
            var p2 = points[i + 1];
            var p3 = i + 2 < points.Count ? points[i + 2] : p2;
            var c1 = new Point(p1.X + (p2.X - p0.X) / 6.0, p1.Y + (p2.Y - p0.Y) / 6.0);
            var c2 = new Point(p2.X - (p3.X - p1.X) / 6.0, p2.Y - (p3.Y - p1.Y) / 6.0);
            line.Segments.Add(new BezierSegment(c1, c2, p2, true));
        }
        LinePath.Data = new PathGeometry(new[] { line });
        var fill = new PathFigure { StartPoint = new Point(points[0].X, h), IsClosed = true };
        fill.Segments.Add(new LineSegment(points[0], true));
        for (var i = 0; i < points.Count - 1; i++)
        {
            var p0 = i > 0 ? points[i - 1] : points[i];
            var p1 = points[i];
            var p2 = points[i + 1];
            var p3 = i + 2 < points.Count ? points[i + 2] : p2;
            var c1 = new Point(p1.X + (p2.X - p0.X) / 6.0, p1.Y + (p2.Y - p0.Y) / 6.0);
            var c2 = new Point(p2.X - (p3.X - p1.X) / 6.0, p2.Y - (p3.Y - p1.Y) / 6.0);
            fill.Segments.Add(new BezierSegment(c1, c2, p2, true));
        }
        fill.Segments.Add(new LineSegment(new Point(points[^1].X, h), true));
        FillPath.Data = new PathGeometry(new[] { fill });
    }
}
