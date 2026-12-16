using ArchivalSync.App.Views;
using ArchivalSync.Core;
using ArchivalSync.Model;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace ArchivalSync.App;

/// <summary>
/// The main window: navigation, sync status, notices, and the page for the route. It draws each
/// state it is handed and keeps only what is being typed and where it is scrolled. Settings opens
/// from the notification-area menu, as on macOS.
/// </summary>
public sealed partial class MainWindow : Window
{
    private static readonly TimeSpan Poll = TimeSpan.FromSeconds(15);

    private readonly AppShell shell;
    private readonly Confirmer confirmer;
    private readonly DispatcherQueueTimer poll;
    private readonly SetupView setup;
    private readonly ActivityView activity;
    private readonly BrowserView browser;
    private readonly HistoryView history;
    /// <summary>Set while the navigation's selection is changed to match the state.</summary>
    private bool selecting;

    public MainWindow(AppShell shell)
    {
        this.shell = shell;
        InitializeComponent();
        setup = new SetupView(shell);
        activity = new ActivityView(shell);
        browser = new BrowserView(shell);
        history = new HistoryView(shell);
        confirmer = new Confirmer(shell, this, ConfirmPlace.Main);
        WindowHelp.Dress(this, 1100, 760, 480, 400);

        poll = DispatcherQueue.CreateTimer();
        poll.Interval = Poll;
        poll.Tick += (_, _) =>
        {
            var minimized = AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized };
            if (AppWindow.IsVisible && !minimized)
            {
                shell.Send(new Event.Refresh());
            }
        };
        poll.Start();

        shell.Changed += Render;
        Closed += (_, _) =>
        {
            shell.Changed -= Render;
            poll.Stop();
        };
        Render(shell.State);
    }

    /// <summary>Brings the window forward and reads the folder again.</summary>
    public void Bring()
    {
        WindowHelp.Bring(this);
        shell.Send(new Event.Refresh());
    }

    private void Render(State state)
    {
        AppWindow.Title = state.Name ?? Copy.T("app.title");
        var view = Screen.Main(state);
        Nav.IsPaneVisible = view.Navigation;
        Commands.Visibility = view.Navigation ? Visibility.Visible : Visibility.Collapsed;

        RenderCommands(state);
        RenderSyncBar(view.Navigation ? state.Folder?.Synced : null);
        RenderSyncProgress(view.Navigation ? state.Folder?.Synced : null);
        RenderBars(state);

        selecting = true;
        Nav.SelectedItem = view.Page switch
        {
            Core.Page.Activity => ActivityItem,
            Core.Page.Browser => FilesItem,
            Core.Page.Graph => HistoryItem,
            _ => null,
        };
        selecting = false;

        FrameworkElement page = view.Page switch
        {
            Core.Page.Activity => activity,
            Core.Page.Browser => browser,
            Core.Page.Graph => history,
            _ => setup,
        };
        if (!ReferenceEquals(PageHost.Content, page))
        {
            PageHost.Content = page;
        }
        switch (page)
        {
            case SetupView v: v.Render(state); break;
            case ActivityView v: v.Render(state); break;
            case BrowserView v: v.Render(state); break;
            case HistoryView v: v.Render(state); break;
        }
        confirmer.Render(state);
    }

    private void RenderCommands(State state)
    {
        var synced = state.Folder?.Synced;
        SyncedText.Text = synced is null ? "" : Words.Synced(synced);
        SyncedText.Foreground = WindowHelp.Brush(
            synced is not null && Words.Failing(synced) ? "SystemFillColorCriticalBrush" : "TextFillColorSecondaryBrush");

        var progress = state.Working?.Progress;
        Progress.Visibility = progress is null ? Visibility.Collapsed : Visibility.Visible;
        Progress.Value = progress ?? 0;
        var busy = progress is null && (state.Loading || state.Working is not null);
        Busy.IsActive = busy;
        Busy.Visibility = busy ? Visibility.Visible : Visibility.Collapsed;

        ShowDeletedBox.Visibility = state.Owner ? Visibility.Visible : Visibility.Collapsed;
        ShowDeletedBox.IsChecked = state.ShowDeleted;
    }

    private void RenderSyncProgress(Synced? synced)
    {
        var progress = synced is { Syncing: true } ? synced.Progress : null;
        SyncProgressPanel.Visibility = progress is null ? Visibility.Collapsed : Visibility.Visible;
        if (progress is null)
        {
            return;
        }
        var fraction = Words.Fraction(progress);
        SyncProgressBar.IsIndeterminate = fraction is null;
        SyncProgressBar.Value = fraction ?? 0;
        SyncPhaseText.Text = Words.Phase(progress);
        SyncDoneText.Text = Words.Done(progress);
        SyncPathText.Text = progress.Path ?? "";
        SyncPathText.Visibility = progress.Path is null ? Visibility.Collapsed : Visibility.Visible;
    }

    /// <summary>Stays open while a retry runs, so the bar shows how the retry went.</summary>
    private void RenderSyncBar(Synced? synced)
    {
        if (synced is null || !Words.Failed(synced))
        {
            SyncBar.IsOpen = false;
            return;
        }
        SyncBar.Title = Words.Synced(synced);
        SyncBar.Message = Words.Reason(synced) ?? "";
        SyncNowButton.Visibility = synced.Removed ? Visibility.Collapsed : Visibility.Visible;
        SyncNowButton.IsEnabled = !synced.Syncing;
        SyncBar.IsOpen = true;
    }

    private void OnSyncNow(object sender, RoutedEventArgs e) => shell.Send(new Event.SyncNow());

    private void RenderBars(State state)
    {
        if (state.Notice is { } notice)
        {
            NoticeBar.Title = Words.Notice(notice.Kind);
            NoticeBar.Message = notice.Detail;
            NoticeBar.IsOpen = true;
        }
        else
        {
            NoticeBar.IsOpen = false;
        }

        ReplacedBars.Children.Clear();
        if (!Screen.ShowsReplaced(state))
        {
            return;
        }
        foreach (var replaced in state.Folder!.Replaced)
        {
            var link = new HyperlinkButton { Content = Copy.T("replaced.open") };
            link.Click += (_, _) => shell.Send(new Event.Navigate(new Route.Graph(replaced.Path, replaced.Rev)));
            var bar = new InfoBar
            {
                Severity = InfoBarSeverity.Warning,
                Message = Words.Replaced(replaced),
                IsOpen = true,
                IsClosable = true,
                ActionButton = link,
            };
            bar.CloseButtonClick += (_, _) => shell.Send(new Event.DismissReplaced(replaced.Path));
            ReplacedBars.Children.Add(bar);
        }
    }

    private void OnItemInvoked(NavigationView sender, NavigationViewItemInvokedEventArgs args)
    {
        if (selecting)
        {
            return;
        }
        Route? route = (args.InvokedItemContainer?.Tag as string) switch
        {
            "activity" => new Route.Activity(),
            "browser" => new Route.Browser(null, ""),
            "graph" => new Route.Graph("", null),
            _ => null,
        };
        if (route is not null)
        {
            shell.Send(new Event.Navigate(route));
        }
    }

    private void OnNoticeClosed(InfoBar sender, object args) => shell.Send(new Event.DismissNotice());

    private void OnShowDeleted(object sender, RoutedEventArgs e) =>
        shell.Send(new Event.ShowDeleted(ShowDeletedBox.IsChecked == true));
}
