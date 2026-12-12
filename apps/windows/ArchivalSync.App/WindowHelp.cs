using ArchivalSync.Core;
using ArchivalSync.Model;
using Microsoft.UI.Composition.SystemBackdrops;
using Microsoft.UI.Windowing;
using Microsoft.UI.Xaml;
using Microsoft.UI.Xaml.Controls;
using Microsoft.UI.Xaml.Media;

namespace ArchivalSync.App;

/// <summary>What both windows do the same way: size, backdrop, icon, and the confirmation dialog.</summary>
internal static class WindowHelp
{
    public static void Dress(Window window, int width, int height, int minWidth, int minHeight)
    {
        // Mica on Windows 11; Windows 10 keeps the solid background the content draws.
        if (MicaController.IsSupported())
        {
            window.SystemBackdrop = new MicaBackdrop();
        }
        var app = window.AppWindow;
        app.SetIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "icon.ico"));
        var hwnd = new Windows.Win32.Foundation.HWND(WinRT.Interop.WindowNative.GetWindowHandle(window));
        var dpi = Windows.Win32.PInvoke.GetDpiForWindow(hwnd);
        var scale = dpi == 0 ? 1.0 : dpi / 96.0;
        app.Resize(new Windows.Graphics.SizeInt32((int)(width * scale), (int)(height * scale)));
        if (app.Presenter is OverlappedPresenter presenter)
        {
            presenter.PreferredMinimumWidth = (int)(minWidth * scale);
            presenter.PreferredMinimumHeight = (int)(minHeight * scale);
        }
    }

    public static void Bring(Window window)
    {
        if (window.AppWindow.Presenter is OverlappedPresenter { State: OverlappedPresenterState.Minimized } presenter)
        {
            presenter.Restore();
        }
        window.Activate();
    }

    public static Brush Brush(string key) => (Brush)Application.Current.Resources[key];
}

/// <summary>Which window answers a confirmation.</summary>
internal enum ConfirmPlace
{
    Main,
    Settings,
}

/// <summary>
/// Shows the state's confirmation as a dialog and sends the person's answer. Stopping a folder is
/// asked for in Settings, so it is answered there; everything else in the main window, as on macOS.
/// </summary>
internal sealed class Confirmer(AppShell shell, Window owner, ConfirmPlace place)
{
    public static ConfirmPlace PlaceOf(Confirmation confirmation) =>
        confirmation is Confirmation.RemoveFolder ? ConfirmPlace.Settings : ConfirmPlace.Main;

    private ContentDialog? dialog;
    private Confirmation? showing;
    /// <summary>The confirmation last answered, until the engine clears it.</summary>
    private Confirmation? answered;
    /// <summary>Dialogs closing because the state no longer asks; they send no answer.</summary>
    private readonly HashSet<ContentDialog> withdrawn = [];

    public void Render(State state)
    {
        if (state.Confirming is null)
        {
            answered = null;
        }
        if (state.Confirming is { } confirming && PlaceOf(confirming) == place && !Equals(confirming, answered))
        {
            if (dialog is null || !Equals(showing, confirming))
            {
                Show(confirming);
            }
        }
        else if (dialog is not null)
        {
            Withdraw();
        }
    }

    private async void Show(Confirmation confirming)
    {
        if (owner.Content?.XamlRoot is not { } root)
        {
            return;
        }
        if (dialog is not null)
        {
            Withdraw();
        }
        showing = confirming;
        var typed = Words.Typed(confirming);
        var panel = new StackPanel { Spacing = 12 };
        panel.Children.Add(new TextBlock { Text = Words.Question(confirming), TextWrapping = TextWrapping.Wrap });
        var current = new ContentDialog
        {
            XamlRoot = root,
            Content = panel,
            PrimaryButtonText = Copy.T("confirm.ok"),
            CloseButtonText = Copy.T("confirm.cancel"),
            DefaultButton = ContentDialogButton.Close,
        };
        if (typed is not null)
        {
            var input = new TextBox { Header = Copy.T("confirm.typed", ("text", typed)) };
            input.TextChanged += (_, _) => current.IsPrimaryButtonEnabled = input.Text.Trim() == typed;
            current.IsPrimaryButtonEnabled = false;
            panel.Children.Add(input);
        }
        dialog = current;
        var answer = await current.ShowAsync();
        if (ReferenceEquals(dialog, current))
        {
            dialog = null;
            showing = null;
        }
        if (withdrawn.Remove(current))
        {
            return;
        }
        answered = confirming;
        shell.Send(answer == ContentDialogResult.Primary ? new Event.Confirm() : new Event.Cancel());
    }

    private void Withdraw()
    {
        if (dialog is null)
        {
            return;
        }
        withdrawn.Add(dialog);
        dialog.Hide();
        dialog = null;
        showing = null;
    }
}
