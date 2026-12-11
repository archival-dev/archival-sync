using ArchivalSync.Model;

namespace ArchivalSync.Core.Tests;

public class ScreenTests
{
    [Fact]
    public void Setup_shows_without_navigation_until_connected()
    {
        var state = Make.State(Connection.None, new Route.Graph("a", null));
        Assert.Equal(new MainView(Page.Setup, false), Screen.Main(state));
        Assert.Equal(new MainView(Page.Setup, false), Screen.Main(Make.State(Connection.Connecting)));
    }

    [Fact]
    public void Connected_shows_the_route_screen_with_navigation()
    {
        Assert.Equal(new MainView(Page.Setup, false), Screen.Main(Make.State(route: new Route.Setup())));
        Assert.Equal(new MainView(Page.Activity, true), Screen.Main(Make.State()));
        Assert.Equal(new MainView(Page.Browser, true), Screen.Main(Make.State(route: new Route.Browser(null, ""))));
        Assert.Equal(new MainView(Page.Graph, true), Screen.Main(Make.State(route: new Route.Graph("", null))));
        Assert.Equal(new MainView(Page.Activity, true), Screen.Main(Make.State(route: new Route.Settings())));
    }

    [Fact]
    public void A_graph_or_listing_shows_only_for_the_routes_path()
    {
        var graph = Make.Graph("a.txt", false, Make.Node(0, head: true));
        Assert.Same(graph, Screen.Graph(Make.State(route: new Route.Graph("a.txt", "n0"), graph: graph)));
        Assert.Null(Screen.Graph(Make.State(route: new Route.Graph("b.txt", "n0"), graph: graph)));
        Assert.Equal("n0", Screen.Revision(Make.State(route: new Route.Graph("a.txt", "n0"), graph: graph))?.Id);
        Assert.Null(Screen.Revision(Make.State(route: new Route.Graph("a.txt", null), graph: graph)));
    }

    [Fact]
    public void Folders_set_up_and_replaced_are_counted()
    {
        var synced = new Synced(null, null, false);
        Assert.False(Screen.SetUp(Make.State()));
        var state = Make.State(folder: Make.Folder(new FolderSummary("C:\\a", synced, 2), new FolderSummary("D:\\b", synced, 1)));
        Assert.True(Screen.SetUp(state));
        Assert.Equal(3, Screen.ReplacedCount(state));
    }

    [Fact]
    public void Crumbs_name_each_folder_with_its_path()
    {
        Assert.Equal([("All files", ""), ("a", "a"), ("b", "a/b")], Screen.Crumbs("a/b", "All files"));
        Assert.Equal("a", Screen.Parent("a/b.txt"));
        Assert.Equal("", Screen.Parent("b.txt"));
    }

    [Fact]
    public void Revision_actions_follow_the_web_rules()
    {
        var head = Make.Node(0, head: true);
        var older = Make.Node(1);
        var tip = Make.Node(2, lane: 1, onMain: false, tip: true);
        var file = Make.Graph("a.txt", false, head, older, tip);
        var pins = new Dictionary<string, string>();

        var atHead = RevisionActions.For(Make.State(graph: file, pins: pins), file, head);
        Assert.True(atHead.Download);
        Assert.True(atHead.CheckOut);
        Assert.False(atHead.ReturnToMain);
        Assert.False(atHead.Reset);
        Assert.False(atHead.Promote);
        Assert.False(atHead.ResetFolder);
        Assert.True(atHead.Enabled);

        Assert.True(RevisionActions.For(Make.State(graph: file, pins: pins), file, older).Reset);
        Assert.True(RevisionActions.For(Make.State(graph: file, pins: pins), file, tip).Promote);
        Assert.False(RevisionActions.For(Make.State(graph: file, pins: pins, readOnly: true), file, tip).Promote);

        var held = new Dictionary<string, string> { ["a.txt"] = older.Id };
        var pinned = RevisionActions.For(Make.State(graph: file, pins: held), file, older);
        Assert.False(pinned.CheckOut);
        Assert.True(pinned.ReturnToMain);

        Assert.False(RevisionActions.For(Make.State(graph: file, working: new Working(null)), file, head).Enabled);

        var folder = Make.Graph("", true, Make.Node(0, head: true, size: null), Make.Node(1, size: null));
        Assert.False(RevisionActions.For(Make.State(graph: folder), folder, folder.Nodes[0]).ResetFolder);
        var row1 = RevisionActions.For(Make.State(graph: folder), folder, folder.Nodes[1]);
        Assert.True(row1.ResetFolder);
        Assert.False(row1.Download);
    }

    [Fact]
    public void Revision_events_carry_the_graph_path()
    {
        var node = Make.Node(1, size: 42);
        var graph = Make.Graph("a.txt", false, node);
        var download = Assert.IsType<Event.Download>(RevisionActions.DownloadEvent(graph, node));
        Assert.Equal("a.txt", download.Path);
        Assert.Equal(42ul, download.Size);
        Assert.Equal(new At.Rev("n1"), download.At);
        Assert.Equal(new Event.ResetFolder("a.txt", "c1"), RevisionActions.ResetFolderEvent(graph, node));
    }
}
