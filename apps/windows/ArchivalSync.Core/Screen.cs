using ArchivalSync.Model;
using ArchivalSync.Model.History;

namespace ArchivalSync.Core;

/// <summary>The pages the main window shows.</summary>
public enum Page
{
    Setup,
    Activity,
    Browser,
    Graph,
}

/// <summary>What the main window shows: a page, and whether the navigation is shown over it.\n/// Setup shows on its own, as on macOS.</summary>
public sealed record MainView(Page Page, bool Navigation);

/// <summary>
/// Which screen shows for a state, by the rules of the web UI's views (<c>setup.ts</c>,
/// <c>settings.ts</c> and the others). Settings is a window of its own here, drawn from
/// <c>state.folder</c> whatever the route is.
/// </summary>
public static class Screen
{
    public static bool Connected(State state) => state.Connection == Connection.Connected;

    public static MainView Main(State state)
    {
        if (!Connected(state))
        {
            return new(Page.Setup, false);
        }
        return state.Route switch
        {
            Route.Setup => new(Page.Setup, false),
            Route.Browser => new(Page.Browser, true),
            Route.Graph => new(Page.Graph, true),
            _ => new(Page.Activity, true),
        };
    }

    /// <summary>Whether any folder is synced; the main window opens at launch when none is.</summary>
    public static bool SetUp(State state) => state.Folder is { Folders.Length: > 0 };

    /// <summary>How many replaced revisions every synced folder holds.</summary>
    public static long ReplacedCount(State state) =>
        state.Folder?.Folders.Sum(folder => (long)folder.Replaced) ?? 0;

    public static bool ShowsReplaced(State state) =>
        Connected(state) && state.Folder is { Replaced.Length: > 0 };

    /// <summary>The listing, where it is of the folder the route names.</summary>
    public static Listing? Listing(State state) =>
        state.Route is Route.Browser browser && state.Listing?.Path == browser.Path ? state.Listing : null;

    /// <summary>The graph, where it is of the path the route names.</summary>
    public static Graph? Graph(State state) =>
        state.Route is Route.Graph route && state.Graph?.Path == route.Path ? state.Graph : null;

    /// <summary>The node the route selects, in the graph of the path it names.</summary>
    public static Node? Revision(State state) =>
        state.Route is Route.Graph route && Graph(state) is { } graph
            ? graph.Nodes.FirstOrDefault(node => node.Id == route.Node)
            : null;

    /// <summary>The folder a path is in; the empty path for one at the root.</summary>
    public static string Parent(string path)
    {
        var end = path.LastIndexOf('/');
        return end < 0 ? "" : path[..end];
    }

    /// <summary>
    /// Whether a file's or folder's history offers to delete it with its history: to an owner who
    /// can write, below the top folder, while some of that history is not deleted yet.
    /// </summary>
    public static bool DeletesWithHistory(State state, Graph graph) =>
        state.Owner && !state.ReadOnly && graph.Path != "" && graph.Nodes.Any(node => !node.Deleted);

    /// <summary>The folder a graph's files are browsed in.</summary>
    public static string BrowseFolder(Graph graph) => graph.Folder ? graph.Path : Parent(graph.Path);

    /// <summary>A path's folders as crumbs: the root, then one per name, each with its path.</summary>
    public static IReadOnlyList<(string Label, string Path)> Crumbs(string path, string rootLabel)
    {
        var parts = path.Split('/', StringSplitOptions.RemoveEmptyEntries);
        var crumbs = new List<(string, string)> { (rootLabel, "") };
        for (var i = 0; i < parts.Length; i++)
        {
            crumbs.Add((parts[i], string.Join('/', parts[..(i + 1)])));
        }
        return crumbs;
    }
}

/// <summary>Which of a revision's actions show, by the rules of <c>revision.ts</c>.</summary>
public sealed record RevisionActions(
    bool Download,
    bool CheckOut,
    bool ReturnToMain,
    bool Promote,
    bool Reset,
    bool ResetFolder,
    bool Enabled)
{
    public static RevisionActions For(State state, Graph graph, Node node)
    {
        var file = !graph.Folder;
        string? pinned = null;
        if (file && state.Pins is { } pins && pins.TryGetValue(graph.Path, out var held))
        {
            pinned = held;
        }
        var content = node.Size is not null && !node.Deleted;
        return new(
            Download: file && content,
            CheckOut: file && state.Pins is not null && content && pinned != node.Id,
            ReturnToMain: pinned is not null,
            Promote: !state.ReadOnly && file && node.Tip && !node.Deleted,
            Reset: !state.ReadOnly && file && node.OnMain && !node.Head && !node.Deleted,
            ResetFolder: !state.ReadOnly && !file && node.Row > 0 && !node.Deleted,
            Enabled: state.Working is null);
    }

    public static Event DownloadEvent(Graph graph, Node node) =>
        new Event.Download(graph.Path, node.Size ?? 0, new At.Rev(node.Id));

    public static Event CheckOutEvent(Graph graph, Node node) => new Event.CheckOut(graph.Path, node.Id);

    public static Event ReturnEvent(Graph graph) => new Event.ReturnToMain(graph.Path);

    public static Event PromoteEvent(Graph graph, Node node) => new Event.Promote(graph.Path, node.Id);

    public static Event ResetEvent(Graph graph, Node node) => new Event.Reset(graph.Path, node.Id);

    public static Event ResetFolderEvent(Graph graph, Node node) => new Event.ResetFolder(graph.Path, node.Commit);

    public static Event DeleteWithHistoryEvent(Graph graph) => new Event.DeleteWithHistory(graph.Path);
}
