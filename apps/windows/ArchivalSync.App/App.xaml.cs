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
        tray = new TrayIcon(Path.Combine(AppContext.BaseDirectory, "Assets", "icon.ico"), Copy.T("app.title"),
        [
            (Copy.T("tray.open"), () => shell.OpenMain()),
            (Copy.T("tray.sync"), () => shell.Send(new Model.Event.SyncNow())),
            (Copy.T("nav.settings"), () => shell.OpenSettings()),
            (Copy.T("tray.quit"), Quit),
        ], () => shell.OpenMain());
        AppInstance.GetCurrent().Activated += (_, _) => ui.TryEnqueue(() => shell.OpenMain());

        await shell.StartAsync();
        if (!background || !Screen.SetUp(shell.State))
        {
            shell.OpenMain();
        }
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
        shell?.Dispose();
        Exit();
    }
}
