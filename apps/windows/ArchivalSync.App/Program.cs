using Microsoft.UI.Dispatching;
using Microsoft.UI.Xaml;
using Microsoft.Windows.AppLifecycle;

namespace ArchivalSync.App;

public static class Program
{
    /// <summary>The app's identity: its AppUserModelID, single-instance key and config folder.</summary>
    public const string Id = "dev.archival.sync";

    [STAThread]
    private static int Main(string[] args)
    {
        try
        {
            WinRT.ComWrappersSupport.InitializeComWrappers();
            var instance = AppInstance.FindOrRegisterForKey(Id);
            if (!instance.IsCurrent)
            {
                // A second launch opens the first instance's main window and exits.
                var activation = AppInstance.GetCurrent().GetActivatedEventArgs();
                Task.Run(() => instance.RedirectActivationToAsync(activation).AsTask()).Wait();
                return 0;
            }
            var background = args.Contains("--background", StringComparer.OrdinalIgnoreCase);
            Application.Start(start =>
            {
                var context = new DispatcherQueueSynchronizationContext(DispatcherQueue.GetForCurrentThread());
                SynchronizationContext.SetSynchronizationContext(context);
                _ = new App(background);
            });
            return 0;
        }
        catch (Exception error)
        {
            App.Log(error);
            throw;
        }
    }
}
