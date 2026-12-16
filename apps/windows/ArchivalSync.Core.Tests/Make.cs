using ArchivalSync.Model;
using ArchivalSync.Model.History;

namespace ArchivalSync.Core.Tests;

/// <summary>States and graphs for tests, with everything not given left empty.</summary>
internal static class Make
{
    public static State State(
        Connection connection = Connection.Connected,
        Route? route = null,
        Graph? graph = null,
        Listing? listing = null,
        Dictionary<string, string>? pins = null,
        bool readOnly = false,
        Working? working = null,
        bool owner = false,
        Folder? folder = null) =>
        new(
            Connection: connection,
            Name: null,
            ReadOnly: readOnly,
            Owner: owner,
            ShowDeleted: false,
            Route: route ?? new Route.Activity(),
            Heads: null,
            Sessions: null,
            Listing: listing,
            Graph: graph,
            Pins: pins,
            Loading: false,
            Working: working,
            Notice: null,
            Confirming: null,
            Folder: folder ?? Folder(),
            Account: null);

    public static Folder Folder(params FolderSummary[] folders) =>
        new(
            Cloud: false,
            Folders: folders,
            Path: null,
            Machine: null,
            User: null,
            Synced: new Synced(false, null, null, false, null),
            Replaced: [],
            Chosen: null,
            SettingUp: false,
            Badges: null,
            Billing: null);

    public static Node Node(
        uint row,
        uint lane = 0,
        uint[]? parents = null,
        string session = "s",
        ulong? size = 10,
        bool head = false,
        bool onMain = true,
        bool tip = false,
        bool detached = false,
        bool deleted = false) =>
        new(
            Id: $"n{row}",
            Commit: $"c{row}",
            Row: row,
            Lane: lane,
            Parents: parents ?? [],
            Machine: "studio",
            User: "ana",
            Session: session,
            TimeMs: 0,
            Kind: Kind.Edit,
            Paths: 1,
            Size: size,
            Head: head,
            OnMain: onMain,
            Tip: tip,
            Detached: detached,
            Deleted: deleted);

    public static Graph Graph(string path, bool folder, params Node[] nodes) =>
        new(path, folder, ["main", "laptop", "studio"], nodes);
}
