using ArchivalSync.Core;
using ArchivalSync.Model;
using ArchivalSync.Native;
using Microsoft.UI.Dispatching;
using Microsoft.Windows.Storage.Pickers;

namespace ArchivalSync.App;

/// <summary>
/// What the brain draws through. It holds the latest state, raises <see cref="Changed"/> on the
/// UI thread, owns the two windows, and answers the brain's questions with the system pickers.
/// </summary>
public sealed class AppShell : Shell, IDisposable
{
    private readonly DispatcherQueue ui;
    private readonly Action quit;
    private readonly Brain brain;
    /// <summary>How many replaced revisions the last state drawn showed.</summary>
    private long replaced;

    public AppShell(DispatcherQueue ui, Action quit)
    {
        this.ui = ui;
        this.quit = quit;
        var config = Path.Combine(Environment.GetFolderPath(Environment.SpecialFolder.ApplicationData), Program.Id);
        brain = new Brain(this, config, null);
        State = brain.State();
    }

    /// <summary>The state drawn last.</summary>
    public State State { get; private set; }

    /// <summary>Raised on the UI thread with each new state.</summary>
    public event Action<State>? Changed;

    public MainWindow? Main { get; private set; }
    public SettingsWindow? Settings { get; private set; }

    /// <summary>The window whose action a confirmation answers; it shows the dialog.</summary>
    public object? ConfirmOwner { get; private set; }

    public Task StartAsync() => brain.Start();

    /// <summary>Hands the brain what the person did in <paramref name="from"/>.</summary>
    public void Send(Event @event, object? from = null)
    {
        if (from is not null)
        {
            ConfirmOwner = from;
        }
        brain.Send(@event);
    }

    public void Quit() => quit();

    public MainWindow OpenMain()
    {
        if (Main is null)
        {
            Main = new MainWindow(this);
            Main.Closed += (_, _) => Main = null;
        }
        Main.Bring();
        return Main;
    }

    public SettingsWindow OpenSettings()
    {
        if (Settings is null)
        {
            Settings = new SettingsWindow(this);
            Settings.Closed += (_, _) => Settings = null;
        }
        Settings.Bring();
        return Settings;
    }

    // Shell: called on the brain's threads.

    public void Render(State state) => ui.TryEnqueue(() =>
    {
        State = state;
        var now = Screen.ReplacedCount(state);
        if (now > replaced)
        {
            OpenMain();
        }
        replaced = now;
        Changed?.Invoke(state);
    });

    public Task<string?> ChooseFolder() => OnUi(async () =>
    {
        var window = OpenMain();
        var picker = new FolderPicker(window.AppWindow.Id);
        var folder = await picker.PickSingleFolderAsync();
        return folder?.Path;
    });

    public Task<string?> ChooseSavePath(string name) => OnUi(async () =>
    {
        var window = OpenMain();
        var picker = new FileSavePicker(window.AppWindow.Id)
        {
            SuggestedFileName = Path.GetFileNameWithoutExtension(name),
        };
        var extension = Path.GetExtension(name);
        if (extension.Length > 0)
        {
            picker.FileTypeChoices.Add(extension, [extension]);
        }
        var file = await picker.PickSaveFileAsync();
        return file?.Path;
    });

    public void OpenUrl(string url) => ui.TryEnqueue(async () =>
    {
        if (Uri.TryCreate(url, UriKind.Absolute, out var uri))
        {
            await Windows.System.Launcher.LaunchUriAsync(uri);
        }
    });

    /// <summary>Explorer has no badge switch for the person to find.</summary>
    public void OpenBadgeSettings() { }

    public void Show() => ui.TryEnqueue(() => OpenMain());

    private Task<T> OnUi<T>(Func<Task<T>> work)
    {
        var done = new TaskCompletionSource<T>(TaskCreationOptions.RunContinuationsAsynchronously);
        var queued = ui.TryEnqueue(async () =>
        {
            try
            {
                done.SetResult(await work());
            }
            catch (Exception error)
            {
                done.SetException(error);
            }
        });
        if (!queued)
        {
            done.SetCanceled();
        }
        return done.Task;
    }

    public void Dispose()
    {
        Main?.Close();
        Settings?.Close();
        brain.Dispose();
    }
}
