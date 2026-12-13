using System.Diagnostics;
using System.Runtime.InteropServices;
using ArchivalSync.Core;
using Microsoft.UI.Dispatching;

namespace ArchivalSync.App;

/// <summary>
/// Keeps the app up to date. It reads the app's feed soon after the app starts and once a day
/// after, without a window; the update window opens when a newer version is found or the person
/// asks. Installing runs the downloaded installer silently: the installer closes the app, asks
/// for administrator approval, and starts the app again.
/// </summary>
internal sealed class Updates : IDisposable
{
    private static readonly TimeSpan AfterStart = TimeSpan.FromSeconds(30);
    private static readonly TimeSpan Between = TimeSpan.FromHours(1);

    private readonly Updater updater;
    private readonly DispatcherQueueTimer timer;
    private UpdateWindow? window;
    private UpdatePhase? phase;
    private CancellationTokenSource? downloading;

    private Updates(DispatcherQueue ui, Updater updater)
    {
        this.updater = updater;
        timer = ui.CreateTimer();
        timer.Interval = AfterStart;
        timer.Tick += (_, _) =>
        {
            timer.Interval = Between;
            _ = CheckQuietly();
        };
    }

    /// <summary>Null in an app built without <c>UpdatePublicKey</c>: it has no feed it could trust.</summary>
    public static Updates? Create(DispatcherQueue ui)
    {
        var assembly = typeof(Updates).Assembly;
        var key = UpdateFeed.Setting(assembly, "UpdatePublicKey");
        var cpu = UpdateFeed.Cpu(RuntimeInformation.ProcessArchitecture);
        if (!Updater.ValidKey(key) || cpu is null)
        {
            return null;
        }
        try
        {
            var cloud = UpdateFeed.Setting(assembly, "Cloud") == "true";
            var folder = Path.Combine(
                Environment.GetFolderPath(Environment.SpecialFolder.LocalApplicationData), Program.Id, "updates");
            return new Updates(ui, new Updater(UpdateFeed.Url(cloud, cpu), key, UpdateFeed.Version(assembly), folder));
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
            App.Log(error);
            return null;
        }
    }

    public string Installed => updater.Installed;

    /// <summary>The newer version last found, until it is installed or skipped.</summary>
    public Update? Available { get; private set; }

    public event Action? Changed;

    public static Update? Offered(UpdatePhase? phase) => phase switch
    {
        UpdatePhase.Available available => available.Update,
        UpdatePhase.Downloading downloading => downloading.Update,
        UpdatePhase.Installing installing => installing.Update,
        UpdatePhase.Failed failed => failed.Update,
        _ => null,
    };

    private bool Busy => phase is UpdatePhase.Checking or UpdatePhase.Downloading or UpdatePhase.Installing;

    public void Start()
    {
        updater.ClearDownloads();
        timer.Start();
    }

    /// <summary>The scheduled check: shows nothing unless there is a newer version.</summary>
    private async Task CheckQuietly()
    {
        if (Busy || !updater.Due(DateTime.Now))
        {
            return;
        }
        try
        {
            var check = await updater.CheckAsync();
            if (check is { Result: CheckResult.Available, Update: { } update } && !Busy)
            {
                Offer(update);
                Show(new UpdatePhase.Available(update));
            }
        }
        catch (Exception error)
        {
            App.Log(error);
        }
    }

    /// <summary>"Check for Updates…": always answers, and offers a version that was skipped.</summary>
    public async void Check()
    {
        if (Busy)
        {
            window?.Bring();
            return;
        }
        Show(new UpdatePhase.Checking());
        try
        {
            var check = await updater.CheckAsync(evenSkipped: true);
            if (phase is not UpdatePhase.Checking)
            {
                return;
            }
            if (check is { Result: CheckResult.Available, Update: { } update })
            {
                Offer(update);
                Show(new UpdatePhase.Available(update));
            }
            else
            {
                Show(check.Result == CheckResult.Current
                    ? new UpdatePhase.Current()
                    : new UpdatePhase.Failed(UpdateFailure.Check, null));
            }
        }
        catch (Exception error)
        {
            App.Log(error);
            Show(new UpdatePhase.Failed(UpdateFailure.Check, null));
        }
    }

    public void Skip()
    {
        if (Offered(phase) is { } update)
        {
            updater.Skip(update);
            Offer(null);
        }
        window?.Close();
    }

    public async void Install()
    {
        if (Busy || Offered(phase) is not { } update)
        {
            return;
        }
        var canceling = downloading = new CancellationTokenSource();
        Show(new UpdatePhase.Downloading(update, null));
        try
        {
            var progress = new Progress<double>(fraction =>
            {
                if (phase is UpdatePhase.Downloading && !canceling.IsCancellationRequested)
                {
                    Show(new UpdatePhase.Downloading(update, fraction), bring: false);
                }
            });
            var installer = await updater.DownloadAsync(update, progress, canceling.Token);
            canceling.Token.ThrowIfCancellationRequested();
            Show(new UpdatePhase.Installing(update));
            await Run(update, installer);
        }
        catch (OperationCanceledException)
        {
            phase = null;
        }
        catch (UpdateException error)
        {
            Show(new UpdatePhase.Failed(error.Why, update));
        }
        catch (Exception error)
        {
            App.Log(error);
            Show(new UpdatePhase.Failed(phase is UpdatePhase.Installing ? UpdateFailure.Install : UpdateFailure.Download, update));
        }
        finally
        {
            downloading = null;
            canceling.Dispose();
        }
    }

    /// <summary>
    /// Runs the installer without its wizard. It closes this app before it replaces the files, so
    /// reaching the end of this method means it did not install: approval was refused, or it failed.
    /// </summary>
    private async Task Run(Update update, string installer)
    {
        // Held open so the file cannot be swapped between the check and the run.
        using var held = new FileStream(installer, FileMode.Open, FileAccess.Read, FileShare.Read);
        if (!await updater.VerifyAsync(update, installer))
        {
            throw new UpdateException(UpdateFailure.Signature);
        }
        var start = new ProcessStartInfo(installer) { UseShellExecute = true };
        // /RELAUNCH is this app's own switch: archival-sync.iss starts the app again when it is given.
        foreach (var argument in new[] { "/VERYSILENT", "/SUPPRESSMSGBOXES", "/NORESTART", "/RELAUNCH" })
        {
            start.ArgumentList.Add(argument);
        }
        using var process = Process.Start(start) ?? throw new UpdateException(UpdateFailure.Install);
        await process.WaitForExitAsync();
        throw new UpdateException(UpdateFailure.Install);
    }

    private void Offer(Update? update)
    {
        Available = update;
        Changed?.Invoke();
    }

    private void Show(UpdatePhase next, bool bring = true)
    {
        phase = next;
        if (window is null)
        {
            window = new UpdateWindow(this);
            window.Closed += (_, _) =>
            {
                window = null;
                if (phase is UpdatePhase.Downloading)
                {
                    downloading?.Cancel();
                }
                if (phase is not UpdatePhase.Installing)
                {
                    phase = null;
                }
            };
        }
        window.Render(next);
        if (bring)
        {
            window.Bring();
        }
    }

    public void Dispose()
    {
        timer.Stop();
        downloading?.Cancel();
        window?.Close();
        updater.Dispose();
    }
}
