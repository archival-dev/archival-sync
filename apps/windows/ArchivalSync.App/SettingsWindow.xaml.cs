using ArchivalSync.Core;
using ArchivalSync.Model;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace ArchivalSync.App;

/// <summary>
/// The Settings window: the folders this machine keeps synced, and the plan and storage of the
/// member the folder shown syncs as. It draws from <c>state.folder</c> whatever the route is.
/// </summary>
public sealed partial class SettingsWindow : Window
{
    private readonly AppShell shell;
    private readonly Confirmer confirmer;
    private string? shownFolders;

    public SettingsWindow(AppShell shell)
    {
        this.shell = shell;
        InitializeComponent();
        confirmer = new Confirmer(shell, this, () => false);
        AppWindow.Title = Copy.T("settings.title");
        WindowHelp.Dress(this, 640, 560, 400, 320);
        shell.Changed += Render;
        Closed += (_, _) => shell.Changed -= Render;
        Render(shell.State);
    }

    public void Bring() => WindowHelp.Bring(this);

    private void Render(State state)
    {
        var folder = state.Folder;
        if (folder is null)
        {
            return;
        }
        FoldersEmpty.Visibility = folder.Folders.Length == 0 ? Visibility.Visible : Visibility.Collapsed;
        var key = string.Join('|', folder.Folders.Select(f => $"{f.Path}:{Words.Synced(f.Synced)}:{f.Synced.Error}:{f.Replaced}")) + $"|{folder.Path}";
        if (key != shownFolders)
        {
            shownFolders = key;
            Folders.Children.Clear();
            foreach (var summary in folder.Folders)
            {
                Folders.Children.Add(FolderRow(summary, summary.Path == folder.Path));
            }
        }

        if (folder.Billing is { } billing)
        {
            var (name, usage, bill, standing) = Words.Plan(billing);
            PlanSection.Visibility = Visibility.Visible;
            PlanName.Text = name;
            PlanUsage.Text = usage;
            PlanBill.Text = bill ?? "";
            PlanBill.Visibility = bill is null ? Visibility.Collapsed : Visibility.Visible;
            PlanStanding.Message = standing ?? "";
            PlanStanding.IsOpen = standing is not null;
        }
        else
        {
            PlanSection.Visibility = Visibility.Collapsed;
        }
        confirmer.Render(state);
    }

    private FrameworkElement FolderRow(FolderSummary summary, bool shown)
    {
        var row = new Grid
        {
            ColumnSpacing = 8,
            Padding = new Thickness(12, 8, 12, 8),
            CornerRadius = new CornerRadius(6),
            Background = WindowHelp.Brush("CardBackgroundFillColorDefaultBrush"),
        };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var text = new StackPanel { Spacing = 2 };
        text.Children.Add(new TextBlock { Text = summary.Path, TextTrimming = TextTrimming.CharacterEllipsis });
        var status = new TextBlock
        {
            Text = Words.Synced(summary.Synced),
            Foreground = WindowHelp.Brush(summary.Synced.Error is null ? "TextFillColorSecondaryBrush" : "SystemFillColorCriticalBrush"),
        };
        ToolTipService.SetToolTip(status, summary.Synced.Error);
        text.Children.Add(status);
        if (summary.Replaced > 0)
        {
            text.Children.Add(new TextBlock
            {
                Text = Copy.T("settings.folders.replaced", ("count", summary.Replaced)),
                Foreground = WindowHelp.Brush("SystemFillColorCautionBrush"),
            });
        }
        row.Children.Add(text);

        FrameworkElement show;
        if (shown)
        {
            show = new Border
            {
                Style = (Style)Application.Current.Resources["Pill"],
                Child = new TextBlock { Text = Copy.T("settings.folders.shown") },
            };
        }
        else
        {
            var button = new Button { Content = Copy.T("settings.folders.show"), VerticalAlignment = VerticalAlignment.Center };
            button.Click += (_, _) =>
            {
                shell.Send(new Event.ShowFolder(summary.Path), this);
                shell.OpenMain();
            };
            show = button;
        }
        Grid.SetColumn(show, 1);
        row.Children.Add(show);

        var remove = new Button { Content = Copy.T("settings.folders.remove"), VerticalAlignment = VerticalAlignment.Center };
        remove.Click += (_, _) => shell.Send(new Event.RemoveFolder(summary.Path), this);
        Grid.SetColumn(remove, 2);
        row.Children.Add(remove);
        return row;
    }

    private void OnAdd(object sender, RoutedEventArgs e)
    {
        shell.Send(new Event.Navigate(new Route.Setup()), this);
        shell.OpenMain();
    }
}
