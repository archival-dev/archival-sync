using ArchivalSync.Model.History;

namespace ArchivalSync.Core;

public readonly record struct Point(double X, double Y);

/// <summary>Part of an edge inside one row, in that row's coordinates; <c>Color</c> is a lane colour index.</summary>
public abstract record Segment(int Color);

public sealed record LineSegment(int Color, Point From, Point To) : Segment(Color);

public sealed record CurveSegment(int Color, Point From, Point Control1, Point Control2, Point To) : Segment(Color);

/// <summary>A node's circle: hollow for a tip, hollow and dashed when detached.</summary>
public sealed record Dot(Point Center, double Radius, int Color, bool Hollow, bool Dashed);

/// <summary>One row of a history graph: the node, the edges crossing the row, its dot, and whether
/// it sits in a shaded band.</summary>
public sealed record GraphRow(Node Node, IReadOnlyList<Segment> Segments, Dot Dot, bool Band);

/// <summary>
/// A history graph cut into rows, so each row of the list draws its own piece of it. The geometry
/// is the web UI's (<c>graph.ts</c>): rows 36 high, lanes 20 wide, a node in the middle of its
/// cell, a straight line to a parent in the same lane, and to one in another lane a cubic curve
/// over one row, then straight down.
/// </summary>
public static class GraphGeometry
{
    public const double RowHeight = 36;
    public const double LaneWidth = 20;
    public const double StrokeWidth = 1.5;
    public const int LaneColors = 8;
    private const double Middle = RowHeight / 2;

    public static double X(uint lane) => LaneWidth / 2 + lane * LaneWidth;

    /// <summary>How wide the lines of a graph are.</summary>
    public static double Width(Graph graph) => Math.Max(1, graph.Lanes.Length) * LaneWidth;

    public static int Color(uint lane) => (int)(lane % LaneColors);

    public static IReadOnlyList<GraphRow> Rows(Graph graph)
    {
        var count = graph.Nodes.Length == 0 ? 0 : (int)graph.Nodes.Max(node => node.Row) + 1;
        var segments = new List<Segment>[count];
        for (var i = 0; i < count; i++)
        {
            segments[i] = [];
        }
        var byRow = graph.Nodes.ToDictionary(node => node.Row);
        foreach (var node in graph.Nodes)
        {
            foreach (var parentRow in node.Parents)
            {
                if (byRow.TryGetValue(parentRow, out var parent) && parent.Row > node.Row)
                {
                    Edge(segments, node, parent);
                }
            }
        }

        var rows = new List<GraphRow>(graph.Nodes.Length);
        var band = false;
        for (var index = 0; index < graph.Nodes.Length; index++)
        {
            var node = graph.Nodes[index];
            if (index > 0 && graph.Nodes[index - 1].Session != node.Session)
            {
                band = !band;
            }
            var dot = new Dot(
                new Point(X(node.Lane), Middle),
                node.Head ? 6 : 4.5,
                Color(node.Lane),
                Hollow: node.Tip || node.Detached,
                Dashed: node.Detached);
            rows.Add(new GraphRow(node, segments[node.Row], dot, band));
        }
        return rows;
    }

    private static void Edge(List<Segment>[] rows, Node child, Node parent)
    {
        var color = Color(child.Lane != 0 ? child.Lane : parent.Lane);
        double x1 = X(child.Lane), x2 = X(parent.Lane);
        var (from, to) = ((int)child.Row, (int)parent.Row);
        if (child.Lane == parent.Lane)
        {
            Straight(rows, color, x1, from, to);
            return;
        }
        // The curve from the child's centre to the next row's centre, split at the row boundary,
        // where by symmetry its midpoint lies.
        var mid = (x1 + x2) / 2;
        rows[from].Add(new CurveSegment(color,
            new Point(x1, Middle),
            new Point(x1, Middle + 9),
            new Point((3 * x1 + x2) / 4, Middle + 13.5),
            new Point(mid, RowHeight)));
        rows[from + 1].Add(new CurveSegment(color,
            new Point(mid, 0),
            new Point((x1 + 3 * x2) / 4, 4.5),
            new Point(x2, 9),
            new Point(x2, Middle)));
        Straight(rows, color, x2, from + 1, to);
    }

    /// <summary>A vertical line at <paramref name="x"/> from one row's centre to another's.</summary>
    private static void Straight(List<Segment>[] rows, int color, double x, int from, int to)
    {
        for (var row = from; row <= to; row++)
        {
            var top = row == from ? Middle : 0;
            var bottom = row == to ? Middle : RowHeight;
            if (bottom > top)
            {
                rows[row].Add(new LineSegment(color, new Point(x, top), new Point(x, bottom)));
            }
        }
    }
}
