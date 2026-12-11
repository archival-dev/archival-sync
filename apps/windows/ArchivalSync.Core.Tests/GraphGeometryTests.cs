using System.Globalization;

namespace ArchivalSync.Core.Tests;

public class GraphGeometryTests
{
    [Fact]
    public void A_parent_in_the_same_lane_is_joined_by_a_line_through_each_row()
    {
        var graph = Make.Graph("", true,
            Make.Node(0, parents: [2], head: true),
            Make.Node(1, lane: 1, parents: [2], session: "t"),
            Make.Node(2));
        var rows = GraphGeometry.Rows(graph);

        var top = rows[0].Segments.OfType<LineSegment>().Single();
        Assert.Equal(new LineSegment(0, new Point(10, 18), new Point(10, 36)), top);
        Assert.Contains(new LineSegment(0, new Point(10, 0), new Point(10, 36)), rows[1].Segments);
        Assert.Contains(new LineSegment(0, new Point(10, 0), new Point(10, 18)), rows[2].Segments);
    }

    [Fact]
    public void A_parent_in_another_lane_is_joined_by_a_curve_over_one_row_then_a_line()
    {
        var graph = Make.Graph("", true,
            Make.Node(0, lane: 2, parents: [3]),
            Make.Node(1),
            Make.Node(2),
            Make.Node(3));
        var rows = GraphGeometry.Rows(graph);

        var down = Assert.IsType<CurveSegment>(rows[0].Segments.Single());
        Assert.Equal(new Point(50, 18), down.From);
        Assert.Equal(new Point(30, 36), down.To);
        Assert.Equal(2, down.Color);
        var up = rows[1].Segments.OfType<CurveSegment>().Single();
        Assert.Equal(new Point(30, 0), up.From);
        Assert.Equal(new Point(10, 18), up.To);
        Assert.Contains(new LineSegment(2, new Point(10, 18), new Point(10, 36)), rows[1].Segments);
        Assert.Contains(new LineSegment(2, new Point(10, 0), new Point(10, 36)), rows[2].Segments);
        Assert.Contains(new LineSegment(2, new Point(10, 0), new Point(10, 18)), rows[3].Segments);
    }

    [Fact]
    public void An_edge_from_main_takes_the_parents_colour()
    {
        var graph = Make.Graph("", true, Make.Node(0, parents: [1]), Make.Node(1, lane: 1));
        Assert.All(GraphGeometry.Rows(graph).SelectMany(r => r.Segments), s => Assert.Equal(1, s.Color));
    }

    [Fact]
    public void Dots_show_head_tip_and_detached()
    {
        var rows = GraphGeometry.Rows(Make.Graph("a", false,
            Make.Node(0, head: true),
            Make.Node(1, lane: 1, tip: true),
            Make.Node(2, lane: 9, detached: true)));
        Assert.Equal(new Dot(new Point(10, 18), 6, 0, false, false), rows[0].Dot);
        Assert.Equal(new Dot(new Point(30, 18), 4.5, 1, true, false), rows[1].Dot);
        Assert.Equal(new Dot(new Point(190, 18), 4.5, 1, true, true), rows[2].Dot);
    }

    [Fact]
    public void Bands_alternate_where_the_session_changes()
    {
        var rows = GraphGeometry.Rows(Make.Graph("", true,
            Make.Node(0, session: "a"), Make.Node(1, session: "a"), Make.Node(2, session: "b"), Make.Node(3, session: "c")));
        Assert.Equal([false, false, true, false], rows.Select(r => r.Band));
    }

    [Fact]
    public void Width_is_a_lane_per_lane_name()
    {
        Assert.Equal(60, GraphGeometry.Width(Make.Graph("", true)));
    }
}

public class FormatTests
{
    [Fact]
    public void Bytes_use_decimal_units()
    {
        var invariant = CultureInfo.InvariantCulture;
        Assert.Equal("999 B", Format.Bytes(999, invariant));
        Assert.Equal("1.5 kB", Format.Bytes(1500, invariant));
        Assert.Equal("200 kB", Format.Bytes(200_000, invariant));
        Assert.Equal("2 MB", Format.Bytes(2_000_000, invariant));
    }

    [Fact]
    public void Money_is_dollars()
    {
        Assert.Equal("$12.50", Format.Money(1250));
    }

    [Fact]
    public void Hashes_are_shortened_to_ten()
    {
        Assert.Equal("0123456789", Format.ShortHash("0123456789abcdef"));
        Assert.Equal("abc", Format.ShortHash("abc"));
    }
}
