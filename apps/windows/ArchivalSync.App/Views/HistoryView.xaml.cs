using ArchivalSync.Core;
using ArchivalSync.Model;
using ArchivalSync.Model.History;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Shapes;

namespace ArchivalSync.App.Views;

/// <summary>
/// The history of a file or folder: a row a node, newest first, with the graph drawn down the
/// left; selecting a row opens that version's facts and actions beside the list.
/// </summary>
public sealed partial class HistoryView : UserControl
{
    /// <summary>Below this width the version pane goes under the list.</summary>
    private const double Narrow = 760;

    private readonly AppShell shell;
    private Route.Graph? route;
    private Graph? graph;
    private Node? node;
    private string? shown;
    private IReadOnlyList<(string Label, string Path)> crumbs = [];
    /// <summary>Set while the list's selection is changed to match the state.</summary>
    private bool selecting;

    public HistoryView(AppShell shell)
    {
        this.shell = shell;
        InitializeComponent();
    }

    public void Render(State state)
    {
        if (state.Route is not Route.Graph current)
        {
            return;
        }
        route = current;
        graph = Screen.Graph(state);
        node = Screen.Revision(state);

        crumbs = Screen.Crumbs(current.Path, Copy.T("graph.root"));
        var labels = crumbs.Select(c => c.Label).ToList();
        if (Crumbs.ItemsSource is not List<string> old || !old.SequenceEqual(labels))
        {
            Crumbs.ItemsSource = labels;
        }
        Empty.Visibility = graph is { Nodes.Length: 0 } ? Visibility.Visible : Visibility.Collapsed;
        Show(DeleteButton, graph is not null && Screen.DeletesWithHistory(state, graph), state.Working is null);

        // Rebuild the rows only when what they show changed, so the list keeps its scroll.
        var pinned = state.Pins is { } pins && pins.TryGetValue(current.Path, out var held) ? held : "";
        var key = graph is null ? null
            : $"{graph.Path}|{graph.Folder}|{pinned}|{string.Join(',', graph.Lanes)}|{string.Join(',', graph.Nodes.Select(n => $"{n.Id}{n.Head}{n.Tip}{n.OnMain}{n.Deleted}"))}";
        if (key != shown)
        {
            shown = key;
            RenderLegend(graph);
            List.ItemsSource = graph is null
                ? null
                : GraphGeometry.Rows(graph).Select(row => new HistoryRowItem(state, graph, row)).ToList();
        }

        selecting = true;
        List.SelectedItem = (List.ItemsSource as List<HistoryRowItem>)?.FirstOrDefault(item => item.Node.Id == node?.Id);
        selecting = false;
        RenderPane(state);
    }

    private void RenderLegend(Graph? graph)
    {
        Legend.Items.Clear();
        if (graph is null)
        {
            return;
        }
        var text = WindowHelp.Brush("TextFillColorPrimaryBrush");
        for (var lane = 0; lane < graph.Lanes.Length; lane++)
        {
            var item = new StackPanel { Orientation = Orientation.Horizontal, Spacing = 6 };
            item.Children.Add(new Ellipse
            {
                Width = 10,
                Height = 10,
                VerticalAlignment = VerticalAlignment.Center,
                Fill = GraphCell.LaneBrush(GraphGeometry.Color((uint)lane), text),
            });
            item.Children.Add(new TextBlock { Text = graph.Lanes[lane] });
            Legend.Items.Add(item);
        }
    }

    private void RenderPane(State state)
    {
        if (graph is null || node is null)
        {
            Pane.Visibility = Visibility.Collapsed;
            return;
        }
        Pane.Visibility = Visibility.Visible;
        PathText.Text = graph.Path.Length > 0 ? graph.Path : Copy.T("graph.root");
        IdText.Text = Format.ShortHash(node.Id);
        TimeText.Text = Format.Time(node.TimeMs);
        MachineText.Text = node.Machine;
        UserText.Text = node.User;
        KindText.Text = Words.Kind(node.Kind);
        SizeText.Text = !graph.Folder
            ? node.Size is { } size ? Format.Bytes(size) : Copy.T("revision.deleted")
            : Copy.T("revision.files", ("count", node.Paths));
        PurgedText.Visibility = node.Deleted ? Visibility.Visible : Visibility.Collapsed;

        var actions = RevisionActions.For(state, graph, node);
        Show(DownloadButton, actions.Download, actions.Enabled);
        Show(CheckOutButton, actions.CheckOut, actions.Enabled);
        Show(ReturnButton, actions.ReturnToMain, actions.Enabled);
        Show(PromoteButton, actions.Promote, actions.Enabled);
        Show(ResetButton, actions.Reset, actions.Enabled);
        Show(ResetFolderButton, actions.ResetFolder, actions.Enabled);
    }

    private static void Show(Button button, bool visible, bool enabled)
    {
        button.Visibility = visible ? Visibility.Visible : Visibility.Collapsed;
        button.IsEnabled = enabled;
    }

    private void OnSizeChanged(object sender, SizeChangedEventArgs e)
    {
        var narrow = e.NewSize.Width < Narrow;
        Grid.SetColumn(Pane, narrow ? 0 : 1);
        Grid.SetRow(Pane, narrow ? 1 : 0);
        Pane.Width = narrow ? double.NaN : 320;
    }

    private void Go(Route to) => shell.Send(new Event.Navigate(to));

    private void Act(Func<Graph, Node, Event> make)
    {
        if (graph is not null && node is not null)
        {
            shell.Send(make(graph, node));
        }
    }

    private void OnSelected(object sender, SelectionChangedEventArgs e)
    {
        if (!selecting && route is not null && List.SelectedItem is HistoryRowItem item && item.Node.Id != route.Node)
        {
            Go(new Route.Graph(route.Path, item.Node.Id));
        }
    }

    private void OnCrumb(BreadcrumbBar sender, BreadcrumbBarItemClickedEventArgs args)
    {
        if (args.Index < crumbs.Count)
        {
            Go(new Route.Graph(crumbs[args.Index].Path, null));
        }
    }

    private void OnBrowse(object sender, RoutedEventArgs e)
    {
        if (route is null)
        {
            return;
        }
        var folder = graph is not null ? Screen.BrowseFolder(graph) : Screen.Parent(route.Path);
        Go(new Route.Browser(null, folder));
    }

    private void OnClose(object sender, RoutedEventArgs e)
    {
        if (route is not null)
        {
            Go(new Route.Graph(route.Path, null));
        }
    }

    private void OnBrowseRevision(object sender, RoutedEventArgs e)
    {
        if (graph is not null && node is not null)
        {
            Go(new Route.Browser(node.Commit, Screen.BrowseFolder(graph)));
        }
    }

    private void OnDownload(object sender, RoutedEventArgs e) => Act(RevisionActions.DownloadEvent);

    private void OnCheckOut(object sender, RoutedEventArgs e) => Act(RevisionActions.CheckOutEvent);

    private void OnReturn(object sender, RoutedEventArgs e) => Act((g, _) => RevisionActions.ReturnEvent(g));

    private void OnPromote(object sender, RoutedEventArgs e) => Act(RevisionActions.PromoteEvent);

    private void OnReset(object sender, RoutedEventArgs e) => Act(RevisionActions.ResetEvent);

    private void OnResetFolder(object sender, RoutedEventArgs e) => Act(RevisionActions.ResetFolderEvent);

    private void OnDeleteWithHistory(object sender, RoutedEventArgs e)
    {
        if (graph is not null)
        {
            shell.Send(RevisionActions.DeleteWithHistoryEvent(graph));
        }
    }
}
