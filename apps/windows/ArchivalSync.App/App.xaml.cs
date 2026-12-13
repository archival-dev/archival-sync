using ArchivalSync.Core;
using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.Windows.AppLifecycle;

namespace ArchivalSync.App;

/// <summary>
/// The process: a notification-area icon and no window until one is asked for. It stays alive
/// with no window open, so the taskbar shows it only while a window is.
/// </summary>
public partial class App : Application
{
    private readonly bool background;
    private AppShell? shell;
    private TrayIcon? tray;
    private Updates? updates;

    public App(bool background)
    {
        this.background = background;
        InitializeComponent();
        UnhandledException += (_, e) => Log(e.Exception);
    }

    protected override async void OnLaunched(LaunchActivatedEventArgs args)
    {
        DispatcherShutdownMode = DispatcherShutdownMode.OnExplicitShutdown;
        Windows.Win32.PInvoke.SetCurrentProcessExplicitAppUserModelID(Program.Id);
        var ui = DispatcherQueue.GetForCurrentThread();
        shell = new AppShell(ui, Quit);
        updates = Updates.Create(ui);
        tray = new TrayIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "icon.ico"), Copy.T("app.title"),
            Menu(), () => shell.OpenMain(), Quit);
        if (updates is not null)
        {
            updates.Changed += () =>
            {
                if (tray is not null)
                {
                    tray.Items = Menu();
                }
            };
        }
        AppInstance.GetCurrent().Activated += (_, _) => ui.TryEnqueue(() => shell.OpenMain());

        await shell.StartAsync();
        if (!background || !Screen.SetUp(shell.State))
        {
            shell.OpenMain();
        }
        updates?.Start();
    }

    /// <summary>The notification-area menu; it names the newer version once one is found.</summary>
    private (string Label, Action? Act)[] Menu()
    {
        List<(string Label, Action? Act)> items =
        [
            (Copy.T("tray.open"), () => shell?.OpenMain()),
            (Copy.T("nav.settings"), () => shell?.OpenSettings()),
        ];
        if (updates is not null)
        {
            var label = updates.Available is { } update
                ? Copy.T("tray.updates.available", ("version", update.Version))
                : Copy.T("tray.updates");
            items.Add((label, updates.Check));
        }
        items.Add(TrayIcon.Separator);
        items.Add((Copy.T("tray.quit"), Quit));
        return [.. items];
    }

    /// <summary>Keeps what went wrong in %LOCALAPPDATA%\dev.archival.sync\error.log.</summary>
    internal static void Log(Exception error)
    {
        try
        {
            var dir = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), Program.Id);
            Directory.CreateDirectory(dir);
            File.AppendAllText(Path.Combine(dir, "error.log"), $"{DateTime.Now:O} {error}\n\n");
        }
        catch (IOException)
        {
        }
    }

    private void Quit()
    {
        tray?.Dispose();
        tray = null;
        updates?.Dispose();
        updates = null;
        shell?.Dispose();
        Exit();
    }
}
