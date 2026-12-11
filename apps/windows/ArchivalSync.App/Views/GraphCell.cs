using ArchivalSync.Core;
using Microsoft.UI;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;
using Microsoft.UI.Xaml.Shapes;
using Windows.UI;
using CorePoint = ArchivalSync.Core.Point;
using LineSegment = ArchivalSync.Core.LineSegment;
using XamlPoint = Windows.Foundation.Point;

namespace ArchivalSync.App.Views;

/// <summary>
/// One row's piece of a history graph, drawn as XAML paths from <see cref="GraphGeometry"/>, so the
/// list around it virtualizes and selects as any list does. Lane 0 takes the text colour, so it
/// reads in light and dark.
/// </summary>
public sealed partial class GraphCell : UserControl
{
    /// <summary>The web UI's lane colours; lane 0 is drawn in the text colour instead.</summary>
    private static readonly Color[] Lanes =
    [
        Colors.White,
        Color.FromArgb(255, 0xfe, 0x83, 0x00),
        Color.FromArgb(255, 0x19, 0xa2, 0x8a),
        Color.FromArgb(255, 0x00, 0xd6, 0x76),
        Color.FromArgb(255, 0xe8, 0x79, 0xf9),
        Color.FromArgb(255, 0x22, 0xd3, 0xee),
        Color.FromArgb(255, 0xff, 0xbf, 0x00),
        Color.FromArgb(255, 0xfb, 0x71, 0x85),
    ];

    public static readonly DependencyProperty RowProperty = DependencyProperty.Register(
        nameof(Row), typeof(object), typeof(GraphCell), new PropertyMetadata(null, (cell, _) => ((GraphCell)cell).Draw()));

    private readonly Canvas canvas = new() { Height = GraphGeometry.RowHeight };

    public GraphCell()
    {
        Content = canvas;
        IsHitTestVisible = false;
        RegisterPropertyChangedCallback(ForegroundProperty, (_, _) => Draw());
    }

    public object? Row
    {
        get => GetValue(RowProperty);
        set => SetValue(RowProperty, value);
    }

    public static Brush LaneBrush(int color, Brush text) =>
        color == 0 ? text : new SolidColorBrush(Lanes[color % Lanes.Length]);

    private void Draw()
    {
        canvas.Children.Clear();
        if (Row is not GraphRow row)
        {
            return;
        }
        var text = Foreground ?? WindowHelp.Brush("TextFillColorPrimaryBrush");
        foreach (var segment in row.Segments)
        {
            var figure = new PathFigure();
            switch (segment)
            {
                case LineSegment line:
                    figure.StartPoint = At(line.From);
                    figure.Segments.Add(new Microsoft.UI.Xaml.Media.LineSegment { Point = At(line.To) });
                    break;
                case CurveSegment curve:
                    figure.StartPoint = At(curve.From);
                    figure.Segments.Add(new BezierSegment
                    {
                        Point1 = At(curve.Control1),
                        Point2 = At(curve.Control2),
                        Point3 = At(curve.To),
                    });
                    break;
            }
            var geometry = new PathGeometry();
            geometry.Figures.Add(figure);
            canvas.Children.Add(new Microsoft.UI.Xaml.Shapes.Path
            {
                Data = geometry,
                Stroke = LaneBrush(segment.Color, text),
                StrokeThickness = GraphGeometry.StrokeWidth,
            });
        }
        var dot = row.Dot;
        var brush = LaneBrush(dot.Color, text);
        var circle = new Ellipse
        {
            Width = dot.Radius * 2,
            Height = dot.Radius * 2,
            Fill = dot.Hollow ? WindowHelp.Brush("SolidBackgroundFillColorBaseBrush") : brush,
            Stroke = brush,
            StrokeThickness = GraphGeometry.StrokeWidth,
        };
        if (dot.Dashed)
        {
            // Dash lengths are in stroke widths: 2 and 2 pixels.
            circle.StrokeDashArray = [2 / GraphGeometry.StrokeWidth, 2 / GraphGeometry.StrokeWidth];
        }
        Canvas.SetLeft(circle, dot.Center.X - dot.Radius);
        Canvas.SetTop(circle, dot.Center.Y - dot.Radius);
        canvas.Children.Add(circle);
    }

    private static XamlPoint At(CorePoint point) => new(point.X, point.Y);
}
