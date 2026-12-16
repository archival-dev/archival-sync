using ArchivalSync.Core;
using ArchivalSync.Model;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;

namespace ArchivalSync.App;

/// <summary>
/// The Settings window: the folders this machine keeps synced, and the plan and storage of the
/// member the folder shown syncs as. It draws from <c>state.folder</c> whatever the route is, and
/// answers the confirmation to stop syncing a folder.
/// </summary>
public sealed partial class SettingsWindow : Window
{
    private readonly AppShell shell;
    private readonly Confirmer confirmer;
    private string? shownFolders;
    private Plan? shownPlan;

    public SettingsWindow(AppShell shell)
    {
        this.shell = shell;
        InitializeComponent();
        confirmer = new Confirmer(shell, this, ConfirmPlace.Settings);
        AppWindow.Title = Copy.T("settings.title");
        WindowHelp.Dress(this, 640, 560, 400, 320);
        shell.Changed += Render;
        Closed += (_, _) => shell.Changed -= Render;
        // The engine reads the plan only on its Settings route.
        if (shell.State.Folder?.Cloud == true)
        {
            shell.Send(new Event.Navigate(new Route.Settings()));
        }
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
        var key = string.Join('|', folder.Folders.Select(f => $"{f.Path}:{Words.Synced(f.Synced)}:{f.Synced.Error}:{f.Replaced}:{f.Synced.Progress}"));
        if (key != shownFolders)
        {
            shownFolders = key;
            Folders.Children.Clear();
            foreach (var summary in folder.Folders)
            {
                Folders.Children.Add(FolderRow(summary));
            }
        }

        if (folder.Billing is { } billing)
        {
            var (name, usage, bill, standing) = Words.Plan(billing);
            PlanSection.Visibility = Visibility.Visible;
            PlanName.Text = name;
            shownPlan = billing.Plan;
            PlanChange.Content = Copy.T(billing.Plan == Plan.Free ? "settings.plan.upgrade" : "settings.plan.cancel");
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

    /// <summary>A synced folder as a card: clicking it shows the folder in the main window.</summary>
    private FrameworkElement FolderRow(FolderSummary summary)
    {
        var row = new Grid { ColumnSpacing = 8 };
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        row.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });

        var text = new StackPanel { Spacing = 2 };
        text.Children.Add(new TextBlock { Text = summary.Path, TextTrimming = TextTrimming.CharacterEllipsis });
        var status = new TextBlock
        {
            Text = Words.Synced(summary.Synced),
            Foreground = WindowHelp.Brush(Words.Failing(summary.Synced) ? "SystemFillColorCriticalBrush" : "TextFillColorSecondaryBrush"),
        };
        text.Children.Add(status);
        if (summary.Synced is { Syncing: true, Progress: { } progress })
        {
            var fraction = Words.Fraction(progress);
            text.Children.Add(new ProgressBar
            {
                Maximum = 1,
                Value = fraction ?? 0,
                IsIndeterminate = fraction is null,
                Margin = new Thickness(0, 4, 0, 0),
            });
            text.Children.Add(new TextBlock
            {
                Text = Words.Done(progress),
                Foreground = WindowHelp.Brush("TextFillColorSecondaryBrush"),
            });
        }
        if (Words.Reason(summary.Synced) is { } reason)
        {
            text.Children.Add(new TextBlock
            {
                Text = reason,
                TextWrapping = TextWrapping.Wrap,
                MaxLines = 3,
                TextTrimming = TextTrimming.CharacterEllipsis,
                Foreground = WindowHelp.Brush("TextFillColorSecondaryBrush"),
            });
        }
        if (summary.Replaced > 0)
        {
            text.Children.Add(new TextBlock
            {
                Text = Copy.T("settings.folders.replaced", ("count", summary.Replaced)),
                Foreground = WindowHelp.Brush("SystemFillColorCriticalBrush"),
            });
        }
        var inside = new Grid { ColumnSpacing = 8 };
        inside.ColumnDefinitions.Add(new ColumnDefinition { Width = new GridLength(1, GridUnitType.Star) });
        inside.ColumnDefinitions.Add(new ColumnDefinition { Width = GridLength.Auto });
        inside.Children.Add(text);
        var chevron = new FontIcon
        {
            Glyph = "",
            FontSize = 12,
            VerticalAlignment = VerticalAlignment.Center,
            Foreground = WindowHelp.Brush("TextFillColorTertiaryBrush"),
        };
        Grid.SetColumn(chevron, 1);
        inside.Children.Add(chevron);

        var card = new Button
        {
            Content = inside,
            HorizontalAlignment = HorizontalAlignment.Stretch,
            HorizontalContentAlignment = HorizontalAlignment.Stretch,
            Padding = new Thickness(12, 8, 12, 8),
        };
        card.Click += (_, _) =>
        {
            shell.Send(new Event.ShowFolder(summary.Path));
            shell.OpenMain();
        };
        row.Children.Add(card);

        var remove = new Button { Content = Copy.T("settings.folders.remove"), VerticalAlignment = VerticalAlignment.Center };
        remove.Click += (_, _) => shell.Send(new Event.RemoveFolder(summary.Path));
        Grid.SetColumn(remove, 1);
        row.Children.Add(remove);
        return row;
    }

    private void OnPlanChange(object sender, RoutedEventArgs e)
    {
        if (shownPlan == Plan.Free)
        {
            shell.Send(new Event.Subscribe());
        }
        else if (shownPlan == Plan.Paid)
        {
            shell.Send(new Event.ManageBilling());
        }
    }

    private void OnAdd(object sender, RoutedEventArgs e)
    {
        shell.Send(new Event.Navigate(new Route.Setup()));
        shell.OpenMain();
    }
}
