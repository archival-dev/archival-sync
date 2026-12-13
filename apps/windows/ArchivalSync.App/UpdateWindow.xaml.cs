using ArchivalSync.Core;
using Microsoft.UI.Xaml;

namespace ArchivalSync.App;

/// <summary>
/// The update window: draws the phase <see cref="Updates"/> is in and hands it what the person
/// chose. Closing it while an installer downloads cancels the download.
/// </summary>
public sealed partial class UpdateWindow : Window
{
    private readonly Updates updates;

    internal UpdateWindow(Updates updates)
    {
        this.updates = updates;
        InitializeComponent();
        AppWindow.Title = Copy.T("update.title");
        WindowHelp.Dress(this, 480, 220, 400, 200);
    }

    public void Bring() => WindowHelp.Bring(this);

    internal void Render(UpdatePhase phase)
    {
        Message.Text = phase.Message(updates.Installed);

        var fraction = (phase as UpdatePhase.Downloading)?.Fraction;
        Progress.Visibility = Shown(phase is UpdatePhase.Checking or UpdatePhase.Downloading or UpdatePhase.Installing);
        Progress.IsIndeterminate = fraction is null;
        Progress.Value = fraction ?? 0;

        var update = Updates.Offered(phase);
        var choosing = phase is UpdatePhase.Available or UpdatePhase.Failed { Update: not null };
        Notes.NavigateUri = update?.Notes;
        Notes.Visibility = Shown(choosing && update?.Notes is not null);
        SkipButton.Visibility = Shown(phase is UpdatePhase.Available);
        InstallButton.Visibility = Shown(choosing);
        DismissButton.Visibility = Shown(phase is not (UpdatePhase.Checking or UpdatePhase.Installing));
        DismissButton.Content = Copy.T(phase switch
        {
            UpdatePhase.Downloading => "confirm.cancel",
            UpdatePhase.Available or UpdatePhase.Failed { Update: not null } => "update.later",
            _ => "revision.close",
        });
    }

    private static Visibility Shown(bool shown) => shown ? Visibility.Visible : Visibility.Collapsed;

    private void OnInstall(object sender, RoutedEventArgs e) => updates.Install();

    private void OnSkip(object sender, RoutedEventArgs e) => updates.Skip();

    private void OnDismiss(object sender, RoutedEventArgs e) => Close();
}
