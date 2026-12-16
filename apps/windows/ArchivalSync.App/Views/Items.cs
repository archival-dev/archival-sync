using ArchivalSync.Core;
using ArchivalSync.Model;
using ArchivalSync.Model.History;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace ArchivalSync.App.Views;

// Rows for the lists, made from the state as it is drawn. They carry text ready to show.

public abstract class ActivityItem;

public sealed class SessionItem(Session session) : ActivityItem
{
    public string Machine { get; } = session.Machine;
    public string User { get; } = session.User;
    public string When { get; } = Format.Span(session.FirstMs, session.LastMs);
    public string Count { get; } = Copy.T("activity.session.changes", ("count", session.Changes.Length));
    public string Added { get; } = Copy.T("activity.session.added", ("size", Format.Bytes(session.NewBytes)));
}

public sealed class ChangeItem(Change change) : ActivityItem
{
    public Change Change { get; } = change;
    public string Path { get; } = change.Path;
    public string Kind { get; } = Words.Kind(change.Kind);
    public string Size { get; } = change.Size is { } size ? Format.Bytes(size) : Copy.T("activity.change.deleted");
    public string Added { get; } = change.NewBytes > 0 ? Copy.T("activity.change.added", ("size", Format.Bytes(change.NewBytes))) : "";
    public string When { get; } = Format.Time(change.TimeMs);
    public Visibility PurgedVisibility { get; } = change.Deleted ? Visibility.Visible : Visibility.Collapsed;
}

public sealed partial class ActivityTemplates : DataTemplateSelector
{
    public DataTemplate? Session { get; set; }
    public DataTemplate? Change { get; set; }

    protected override DataTemplate? SelectTemplateCore(object item) => item is SessionItem ? Session : Change;

    protected override DataTemplate? SelectTemplateCore(object item, DependencyObject container) => SelectTemplateCore(item);
}

public sealed class EntryItem(ListingEntry entry, bool listed)
{
    public ListingEntry Entry { get; } = entry;
    public string Name { get; } = entry.Name;
    public bool IsFolder { get; } = entry.Size is null;
    public string Glyph { get; } = entry.Size is null ? "" : "";
    public string Size { get; } = entry.Size is { } size ? Format.Bytes(size) : "";
    public Visibility DownloadVisibility { get; } =
        entry.Size is null || entry.Deleted || !listed ? Visibility.Collapsed : Visibility.Visible;
    public Visibility PurgedVisibility { get; } = entry.Deleted ? Visibility.Visible : Visibility.Collapsed;
    public Visibility SyncingVisibility { get; } = entry.Syncing ? Visibility.Visible : Visibility.Collapsed;
}

public sealed class HistoryRowItem(State state, Graph graph, GraphRow row)
{
    public GraphRow Row { get; } = row;
    public Node Node { get; } = row.Node;
    public double GraphWidth { get; } = GraphGeometry.Width(graph);
    public string When { get; } = Format.Time(row.Node.TimeMs);
    public string Machine { get; } = row.Node.Machine;
    public string User { get; } = row.Node.User;
    public string Kind { get; } = Words.Kind(row.Node.Kind);
    public string Detail { get; } = Words.RowDetail(graph, row.Node);
    public IReadOnlyList<string> Pills { get; } = Words.Pills(state, graph, row.Node);
    public Microsoft.UI.Xaml.Media.Brush? Band { get; } =
        row.Band ? WindowHelp.Brush("SubtleFillColorTertiaryBrush") : null;
}

public sealed class LaneItem(string name, int lane)
{
    public string Name { get; } = name;
    public int Color { get; } = lane % GraphGeometry.LaneColors;
}
