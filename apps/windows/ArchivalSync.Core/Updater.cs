using System.Text.Json;
using NetSparkleUpdater;
using NetSparkleUpdater.Configurations;
using NetSparkleUpdater.Enums;
using NetSparkleUpdater.Events;
using NetSparkleUpdater.Interfaces;
using NetSparkleUpdater.SignatureVerifiers;

namespace ArchivalSync.Core;

/// <summary>A newer version the feed offers.</summary>
public sealed class Update
{
    internal Update(AppCastItem item) => Item = item;

    internal AppCastItem Item { get; }

    public string Version => Item.Version ?? "";

    /// <summary>The page that says what changed; null where the feed names none.</summary>
    public Uri? Notes =>
        Uri.TryCreate(Item.ReleaseNotesLink, UriKind.Absolute, out var uri) && uri.Scheme == Uri.UriSchemeHttps ? uri : null;
}

public enum CheckResult
{
    Current,
    Available,
    /// <summary>The newest version is one the person chose to skip.</summary>
    Skipped,
    Failed,
}

public sealed record Check(CheckResult Result, Update? Update);

public enum UpdateFailure
{
    Check,
    Download,
    /// <summary>The installer is not the one the feed's signature was made for.</summary>
    Signature,
    Install,
}

public sealed class UpdateException(UpdateFailure why, Exception? inner = null) : Exception(why.ToString(), inner)
{
    public UpdateFailure Why { get; } = why;
}

/// <summary>What the update window shows.</summary>
public abstract record UpdatePhase
{
    public sealed record Checking : UpdatePhase;

    public sealed record Current : UpdatePhase;

    public sealed record Available(Update Update) : UpdatePhase;

    /// <summary><paramref name="Fraction"/> is null until the size is known.</summary>
    public sealed record Downloading(Update Update, double? Fraction) : UpdatePhase;

    public sealed record Installing(Update Update) : UpdatePhase;

    public sealed record Failed(UpdateFailure Why, Update? Update) : UpdatePhase;

    public string Message(string installed) => this switch
    {
        Checking => Copy.T("update.checking"),
        Current => Copy.T("update.current", ("version", installed)),
        Available available => Copy.T("update.available", ("version", available.Update.Version), ("installed", installed)),
        Downloading => Copy.T("update.downloading"),
        Installing => Copy.T("update.installing"),
        Failed failed => Copy.T($"update.failed.{Copy.Kebab(failed.Why.ToString())}"),
        _ => "",
    };
}

/// <summary>
/// Checks a Sparkle feed for a newer version and downloads its installer, through NetSparkle
/// without its windows. The feed and the installer must both carry an Ed25519 signature made
/// with the private half of <c>publicKey</c>. When it last checked and the version the person
/// skipped are kept in <c>folder</c>, beside the downloads.
/// </summary>
public sealed class Updater : IDisposable
{
    public static readonly TimeSpan Interval = TimeSpan.FromHours(24);

    private readonly SparkleUpdater sparkle;
    private readonly Ed25519Checker checker;
    private readonly Kept kept;
    private readonly string downloads;
    private readonly SemaphoreSlim one = new(1, 1);

    public Updater(string feed, string publicKey, string installed, string folder)
    {
        if (!ValidKey(publicKey))
        {
            throw new ArgumentException("not a base64 Ed25519 public key", nameof(publicKey));
        }
        Installed = installed;
        downloads = Path.Combine(folder, "downloads");
        Directory.CreateDirectory(downloads);
        kept = new Kept(Path.Combine(folder, "updates.json"), installed);
        checker = new Ed25519Checker(SecurityMode.Strict, publicKey, publicKeyFile: null, readFileBeingVerifiedInChunks: true);
        sparkle = new SparkleUpdater(feed, checker)
        {
            UIFactory = null,
            Configuration = kept,
            LogWriter = new LogWriter(LogWriterOutputMode.None),
            TmpDownloadFilePath = downloads,
            CheckServerFileName = false,
        };
    }

    public string Installed { get; }

    public static bool ValidKey(string publicKey)
    {
        var bytes = new byte[33];
        return Convert.TryFromBase64String(publicKey.Trim(), bytes, out var length) && length == 32;
    }

    /// <summary>Whether a day has passed since the feed was last read.</summary>
    public bool Due(DateTime now) => now - kept.LastCheckTime >= Interval || now < kept.LastCheckTime;

    /// <summary>Installers left by earlier updates.</summary>
    public void ClearDownloads()
    {
        foreach (var file in Directory.EnumerateFiles(downloads))
        {
            try
            {
                File.Delete(file);
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
            }
        }
    }

    /// <summary>Reads the feed. A version the person skipped is offered again only when asked for.</summary>
    public Task<Check> CheckAsync(bool evenSkipped = false) => Alone(async () =>
    {
        var info = await sparkle.CheckForUpdatesQuietly(evenSkipped);
        var newest = info.Updates.Count > 0 ? new Update(info.Updates[0]) : null;
        return info.Status switch
        {
            UpdateStatus.UpdateAvailable when newest is not null => new Check(CheckResult.Available, newest),
            UpdateStatus.UserSkipped when newest is not null => new Check(CheckResult.Skipped, newest),
            UpdateStatus.UpdateNotAvailable => new Check(CheckResult.Current, null),
            _ => new Check(CheckResult.Failed, null),
        };
    });

    public void Skip(Update update) => kept.SetVersionToSkip(update.Version);

    /// <summary>
    /// Downloads the update's installer and returns its path once its signature is verified.
    /// Throws <see cref="UpdateException"/>, or <see cref="OperationCanceledException"/> when canceled.
    /// </summary>
    public Task<string> DownloadAsync(Update update, IProgress<double>? progress = null, CancellationToken cancel = default) =>
        Alone(async () =>
        {
            var path = await sparkle.GetDownloadPathForAppCastItem(update.Item)
                ?? throw new UpdateException(UpdateFailure.Download);
            File.Delete(path);

            var done = new TaskCompletionSource<string>(TaskCreationOptions.RunContinuationsAsynchronously);
            void Finished(AppCastItem item, string file) => done.TrySetResult(file);
            void Corrupt(AppCastItem item, string file) => done.TrySetException(new UpdateException(UpdateFailure.Signature));
            void Failed(AppCastItem item, string? file, Exception error) =>
                done.TrySetException(new UpdateException(UpdateFailure.Download, error));
            void Canceled(AppCastItem item, string file) => done.TrySetCanceled();
            void Progressed(object sender, AppCastItem item, ItemDownloadProgressEventArgs e)
            {
                if (e.TotalBytesToReceive > 0)
                {
                    progress?.Report((double)e.BytesReceived / e.TotalBytesToReceive);
                }
            }

            sparkle.DownloadFinished += Finished;
            sparkle.DownloadedFileIsCorrupt += Corrupt;
            sparkle.DownloadHadError += Failed;
            sparkle.DownloadCanceled += Canceled;
            sparkle.DownloadMadeProgress += Progressed;
            try
            {
                using var canceling = cancel.Register(() =>
                {
                    sparkle.CancelFileDownload();
                    done.TrySetCanceled();
                });
                cancel.ThrowIfCancellationRequested();
                await sparkle.InitAndBeginDownload(update.Item);
                return await done.Task;
            }
            catch
            {
                Remove(path);
                throw;
            }
            finally
            {
                sparkle.DownloadFinished -= Finished;
                sparkle.DownloadedFileIsCorrupt -= Corrupt;
                sparkle.DownloadHadError -= Failed;
                sparkle.DownloadCanceled -= Canceled;
                sparkle.DownloadMadeProgress -= Progressed;
            }
        });

    /// <summary>Whether a file is the installer the feed's signature was made for.</summary>
    public Task<bool> VerifyAsync(Update update, string installer) => Alone(() =>
    {
        try
        {
            var result = checker.VerifySignatureOfFile(update.Item.DownloadSignature ?? "", installer);
            return Task.FromResult(result == ValidationResult.Valid);
        }
        catch (Exception error) when (error is IOException or FormatException or UnauthorizedAccessException)
        {
            return Task.FromResult(false);
        }
    });

    /// <summary>One at a time and off the caller's thread: NetSparkle keeps the download it is on.</summary>
    private Task<T> Alone<T>(Func<Task<T>> work) => Task.Run(async () =>
    {
        await one.WaitAsync();
        try
        {
            return await work();
        }
        finally
        {
            one.Release();
        }
    });

    private static void Remove(string path)
    {
        try
        {
            File.Delete(path);
        }
        catch (Exception error) when (error is IOException or UnauthorizedAccessException)
        {
        }
    }

    public void Dispose() => sparkle.Dispose();

    /// <summary>What NetSparkle remembers between runs, in a file instead of its registry key.</summary>
    private sealed class Kept : Configuration
    {
        private sealed record Saved(DateTime LastCheck, string? Skipped);

        private readonly string path;

        public Kept(string path, string installed) : base(new About(installed))
        {
            this.path = path;
            Reload();
        }

        public override void TouchCheckTime()
        {
            base.TouchCheckTime();
            Save();
        }

        public override void SetVersionToSkip(string version)
        {
            base.SetVersionToSkip(version);
            Save();
        }

        public override void Reload()
        {
            try
            {
                if (JsonSerializer.Deserialize<Saved>(File.ReadAllText(path)) is { } saved)
                {
                    LastCheckTime = saved.LastCheck;
                    LastVersionSkipped = saved.Skipped ?? "";
                }
            }
            catch (Exception error) when (error is IOException or JsonException or UnauthorizedAccessException)
            {
            }
        }

        private void Save()
        {
            try
            {
                File.WriteAllText(path, JsonSerializer.Serialize(new Saved(LastCheckTime, LastVersionSkipped)));
            }
            catch (Exception error) when (error is IOException or UnauthorizedAccessException)
            {
            }
        }
    }

    private sealed class About(string installed) : IAssemblyAccessor
    {
        public string AssemblyCompany => "";
        public string AssemblyCopyright => "";
        public string AssemblyDescription => "";
        public string AssemblyTitle => AssemblyProduct;
        public string AssemblyProduct => Copy.T("app.name");
        public string AssemblyVersion => installed;
    }
}
