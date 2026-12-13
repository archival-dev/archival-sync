using ArchivalSync.Model;
using ArchivalSync.Model.History;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace ArchivalSync.App.Views;

/// <summary>Recent sessions, newest first, each with its changes; a change opens its file's history at it.</summary>
public sealed partial class ActivityView : UserControl
{
    private readonly AppShell shell;
    /// <summary>What the list was made from, so a state with the same sessions keeps its scroll.</summary>
    private string? shown;

    public ActivityView(AppShell shell)
    {
        this.shell = shell;
        InitializeComponent();
    }

    public void Render(State state)
    {
        var sessions = state.Sessions;
        Empty.Visibility = sessions is { Length: 0 } ? Visibility.Visible : Visibility.Collapsed;
        var key = sessions is null ? null : string.Join('|', sessions.Select(s => $"{s.Id}:{s.LastMs}:{s.Changes.Length}:{s.Changes.Count(c => c.Deleted)}"));
        if (key == shown)
        {
            return;
        }
        shown = key;
        var items = new List<ActivityItem>();
        foreach (var session in sessions ?? [])
        {
            items.Add(new SessionItem(session));
            items.AddRange(session.Changes.Reverse().Select(change => new ChangeItem(change)));
        }
        List.ItemsSource = items;
    }

    private void OnItemClick(object sender, ItemClickEventArgs e)
    {
        if (e.ClickedItem is ChangeItem item)
        {
            shell.Send(new Event.Navigate(new Route.Graph(item.Change.Path, item.Change.Rev)));
        }
    }
}
