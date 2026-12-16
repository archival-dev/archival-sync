using ArchivalSync.Core;
using ArchivalSync.Model;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace ArchivalSync.App.Views;

/// <summary>A folder as of main or of a commit: its folders, then its files, each with a download.</summary>
public sealed partial class BrowserView : UserControl
{
    private readonly AppShell shell;
    private Route.Browser? route;
    private string? listingCommit;
    private string? shown;
    private IReadOnlyList<(string Label, string Path)> crumbs = [];

    public BrowserView(AppShell shell)
    {
        this.shell = shell;
        InitializeComponent();
    }

    public void Render(State state)
    {
        if (state.Route is not Route.Browser browser)
        {
            return;
        }
        route = browser;
        crumbs = Screen.Crumbs(browser.Path, Copy.T("browser.root"));
        var labels = crumbs.Select(c => c.Label).ToList();
        if (Crumbs.ItemsSource is not List<string> old || !old.SequenceEqual(labels))
        {
            Crumbs.ItemsSource = labels;
        }
        AtText.Text = browser.Commit is { } commit
            ? Copy.T("browser.at-commit", ("commit", Format.ShortHash(commit)))
            : Copy.T("browser.at-main");
        BackLink.Visibility = browser.Commit is null ? Visibility.Collapsed : Visibility.Visible;

        var listing = Screen.Listing(state);
        listingCommit = listing?.Commit;
        Empty.Visibility = listing is { Entries.Length: 0 } ? Visibility.Visible : Visibility.Collapsed;
        var key = listing is null ? null
            : $"{listing.Commit}/{listing.Path}|{string.Join(',', listing.Entries.Select(e => $"{e.Name}{e.Deleted}{e.Syncing}"))}";
        if (key != shown)
        {
            shown = key;
            var listed = listing is { Commit.Length: > 0 };
            List.ItemsSource = listing?.Entries.Select(entry => new EntryItem(entry, listed)).ToList();
        }
    }

    private void Go(Route to) => shell.Send(new Event.Navigate(to));

    private void OnCrumb(BreadcrumbBar sender, BreadcrumbBarItemClickedEventArgs args)
    {
        if (route is not null && args.Index < crumbs.Count)
        {
            Go(new Route.Browser(route.Commit, crumbs[args.Index].Path));
        }
    }

    private void OnBack(object sender, RoutedEventArgs e)
    {
        if (route is not null)
        {
            Go(new Route.Browser(null, route.Path));
        }
    }

    private void OnHistory(object sender, RoutedEventArgs e)
    {
        if (route is not null)
        {
            Go(new Route.Graph(route.Path, null));
        }
    }

    private void OnItemClick(object sender, ItemClickEventArgs e)
    {
        if (e.ClickedItem is not EntryItem item || route is null)
        {
            return;
        }
        Go(item.IsFolder ? new Route.Browser(route.Commit, item.Entry.Path) : new Route.Graph(item.Entry.Path, null));
    }

    private void OnDownload(object sender, RoutedEventArgs e)
    {
        if ((sender as FrameworkElement)?.Tag is EntryItem { Entry.Size: { } size } item && listingCommit is { } commit)
        {
            shell.Send(new Event.Download(item.Entry.Path, size, new At.Commit(commit)));
        }
    }
}
