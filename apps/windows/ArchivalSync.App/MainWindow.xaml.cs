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
/// state it is handed and keeps only what is being typed and where it is scrolled.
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
        setup = new SetupView(shell, this);
        activity = new ActivityView(shell);
        browser = new BrowserView(shell);
        history = new HistoryView(shell, this);
        confirmer = new Confirmer(shell, this, () => true);
        // The built-in Settings item exists once the navigation has its template.
        Nav.Loaded += (_, _) =>
        {
            if (Nav.SettingsItem is NavigationViewItem settings)
            {
                settings.Content = Copy.T("nav.settings");
            }
        };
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

    public void Bring() => WindowHelp.Bring(this);

    private void Render(State state)
    {
        AppWindow.Title = state.Name ?? Copy.T("app.title");
        var view = Screen.Main(state);
        Nav.IsPaneVisible = view.Navigation;
        Commands.Visibility = view.Navigation ? Visibility.Visible : Visibility.Collapsed;

        RenderCommands(state);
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
            case SetupView v: v.Render(state, view.Navigation); break;
            case ActivityView v: v.Render(state); break;
            case BrowserView v: v.Render(state); break;
            case HistoryView v: v.Render(state); break;
        }
        confirmer.Render(state);
    }

    private void RenderCommands(State state)
    {
        var folder = state.Folder;
        SyncButton.Visibility = folder is null ? Visibility.Collapsed : Visibility.Visible;
        SyncedText.Text = folder is null ? "" : Words.Synced(folder.Synced);
        SyncedText.Foreground = folder?.Synced.Error is not null
            ? WindowHelp.Brush("SystemFillColorCriticalBrush")
            : WindowHelp.Brush("TextFillColorSecondaryBrush");
        ToolTipService.SetToolTip(SyncedText, folder?.Synced.Error);
        MainHash.Text = state.Network?.Main is { } main ? Format.ShortHash(main) : "";
        Progress.Visibility = state.Working is null ? Visibility.Collapsed : Visibility.Visible;
        Progress.IsIndeterminate = state.Working?.Progress is null;
        Progress.Value = state.Working?.Progress ?? 0;
    }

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
            link.Click += (_, _) => shell.Send(new Event.Navigate(new Route.Graph(replaced.Path, replaced.Rev)), this);
            var bar = new InfoBar
            {
                Severity = InfoBarSeverity.Warning,
                Message = Words.Replaced(replaced),
                IsOpen = true,
                IsClosable = true,
                ActionButton = link,
            };
            bar.CloseButtonClick += (_, _) => shell.Send(new Event.DismissReplaced(replaced.Path), this);
            ReplacedBars.Children.Add(bar);
        }
    }

    private void OnItemInvoked(NavigationView sender, NavigationViewItemInvokedEventArgs args)
    {
        if (selecting)
        {
            return;
        }
        if (args.IsSettingsInvoked)
        {
            shell.OpenSettings();
            Render(shell.State);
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
            shell.Send(new Event.Navigate(route), this);
        }
    }

    private void OnSync(object sender, RoutedEventArgs e) => shell.Send(new Event.SyncNow(), this);

    private void OnRefresh(object sender, RoutedEventArgs e) => shell.Send(new Event.Refresh(), this);

    private void OnNoticeClosed(InfoBar sender, object args) => shell.Send(new Event.DismissNotice(), this);
}
