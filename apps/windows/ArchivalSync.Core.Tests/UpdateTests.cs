using System.Net;
using System.Net.Sockets;
using System.Runtime.InteropServices;
using System.Security.Cryptography;
using ArchivalSync.Appcast;

namespace ArchivalSync.Core.Tests;

public class UpdateFeedTests
{
    [Fact]
    public void Each_edition_and_architecture_follows_its_own_feed()
    {
        Assert.Equal("appcast-windows-x64.xml", UpdateFeed.Name(cloud: false, "x64"));
        Assert.Equal("appcast-windows-arm64.xml", UpdateFeed.Name(cloud: false, "arm64"));
        Assert.Equal("appcast-cloud-windows-x64.xml", UpdateFeed.Name(cloud: true, "x64"));
        Assert.Equal("appcast-cloud-windows-arm64.xml", UpdateFeed.Name(cloud: true, "arm64"));
        Assert.Equal(
            "https://github.com/archival-dev/archival-sync/releases/latest/download/appcast-cloud-windows-arm64.xml",
            UpdateFeed.Url(cloud: true, "arm64"));
    }

    [Fact]
    public void A_feed_offers_the_installer_of_its_own_edition_and_architecture()
    {
        Assert.Equal("ArchivalSync-x64-setup.exe", UpdateFeed.Installer(cloud: false, "x64"));
        Assert.Equal("ArchivalSync-arm64-setup.exe", UpdateFeed.Installer(cloud: false, "arm64"));
        Assert.Equal("ArchivalSync-cloud-x64-setup.exe", UpdateFeed.Installer(cloud: true, "x64"));
        Assert.Equal("ArchivalSync-cloud-arm64-setup.exe", UpdateFeed.Installer(cloud: true, "arm64"));
        Assert.Equal(
            "https://github.com/archival-dev/archival-sync/releases/download/v1.2.3/ArchivalSync-cloud-x64-setup.exe",
            UpdateFeed.Download("1.2.3", cloud: true, "x64"));
    }

    [Fact]
    public void Only_the_architectures_with_an_installer_have_a_feed()
    {
        Assert.Equal("x64", UpdateFeed.Cpu(Architecture.X64));
        Assert.Equal("arm64", UpdateFeed.Cpu(Architecture.Arm64));
        Assert.Null(UpdateFeed.Cpu(Architecture.X86));
        Assert.Equal(["x64", "arm64"], UpdateFeed.Cpus);
    }

    [Fact]
    public void The_installed_version_is_the_one_the_assembly_was_built_as()
    {
        Assert.Matches(@"^\d+\.\d+\.\d+$", UpdateFeed.Version(typeof(UpdateFeed).Assembly));
    }

    [Fact]
    public void Every_phase_has_words()
    {
        var keys = Enum.GetNames<UpdateFailure>().Select(n => $"update.failed.{Copy.Kebab(n)}");
        Assert.Equal([], keys.Where(key => !Copy.Has(key)));
        Assert.Equal("You're up to date. Archival Sync 1.0.0 is the newest version.",
            new UpdatePhase.Current().Message("1.0.0"));
        Assert.Equal(Copy.T("update.failed.signature"),
            new UpdatePhase.Failed(UpdateFailure.Signature, null).Message("1.0.0"));
    }

    [Fact]
    public void A_public_key_is_32_bytes_of_base64()
    {
        Assert.True(Updater.ValidKey(new SigningKey(Convert.ToBase64String(new byte[32])).PublicKey));
        Assert.False(Updater.ValidKey(""));
        Assert.False(Updater.ValidKey("not a key"));
        Assert.False(Updater.ValidKey(Convert.ToBase64String(new byte[31])));
    }
}

/// <summary>The feeds name Windows installers, which NetSparkle offers only on Windows.</summary>
public sealed class WindowsFactAttribute : FactAttribute
{
    public WindowsFactAttribute()
    {
        if (!OperatingSystem.IsWindows())
        {
            Skip = "the feeds are for Windows";
        }
    }
}

/// <summary>
/// The updater against a signed release served the way GitHub serves one: the feed of the latest
/// release redirects to the release's own files.
/// </summary>
public sealed class UpdaterTests : IDisposable
{
    private const bool Cloud = true;
    private const string Cpu = "arm64";

    private readonly string root = Directory.CreateTempSubdirectory("archival-sync-updates").FullName;
    private readonly SigningKey key = new(Convert.ToBase64String(RandomNumberGenerator.GetBytes(32)));
    private readonly HttpListener server = new();
    private readonly string releases;
    private string latest = "";

    public UpdaterTests()
    {
        using (var probe = new TcpListener(IPAddress.Loopback, 0))
        {
            probe.Start();
            releases = $"http://localhost:{((IPEndPoint)probe.LocalEndpoint).Port}";
        }
        server.Prefixes.Add($"{releases}/");
        server.Start();
        _ = Serve();
    }

    private string Dist(string version) => Directory.CreateDirectory(Path.Combine(root, "dist", $"v{version}")).FullName;

    private string InstallerPath(string version) => Path.Combine(Dist(version), UpdateFeed.Installer(Cloud, Cpu));

    /// <summary>Publishes a release: an installer and its signed feed.</summary>
    private byte[] Publish(string version, SigningKey? signedWith = null)
    {
        var installer = RandomNumberGenerator.GetBytes(200_000);
        File.WriteAllBytes(InstallerPath(version), installer);
        Feed.Write(Dist(version), version, Cloud, Cpu, signedWith ?? key, releases);
        latest = version;
        return installer;
    }

    private Updater Installed(string version) =>
        new(UpdateFeed.Url(Cloud, Cpu, releases), key.PublicKey, version, Path.Combine(root, "state"));

    private async Task Serve()
    {
        while (server.IsListening)
        {
            HttpListenerContext context;
            try
            {
                context = await server.GetContextAsync();
            }
            catch (Exception error) when (error is HttpListenerException or ObjectDisposedException)
            {
                return;
            }
            var parts = context.Request.Url!.AbsolutePath.Trim('/').Split('/');
            var response = context.Response;
            if (parts is ["latest", "download", var name])
            {
                response.Redirect($"{releases}/download/v{latest}/{name}");
            }
            else if (parts is ["download", var tag, var file] && File.Exists(Path.Combine(root, "dist", tag, file)))
            {
                var bytes = File.ReadAllBytes(Path.Combine(root, "dist", tag, file));
                response.ContentLength64 = bytes.Length;
                if (context.Request.HttpMethod != "HEAD")
                {
                    await response.OutputStream.WriteAsync(bytes);
                }
            }
            else
            {
                response.StatusCode = 404;
            }
            response.Close();
        }
    }

    [WindowsFact]
    public async Task A_newer_release_is_offered_downloaded_and_verified()
    {
        var installer = Publish("1.1.0");
        using var updater = Installed("1.0.0");
        Assert.True(updater.Due(DateTime.Now));

        var check = await updater.CheckAsync();
        Assert.Equal(CheckResult.Available, check.Result);
        Assert.Equal("1.1.0", check.Update!.Version);
        Assert.Equal(new Uri(UpdateFeed.Notes("1.1.0")), check.Update.Notes);
        Assert.False(updater.Due(DateTime.Now));
        Assert.True(updater.Due(DateTime.Now + Updater.Interval));

        var fractions = new List<double>();
        var path = await updater.DownloadAsync(check.Update, new Collect(fractions));
        Assert.Equal(UpdateFeed.Installer(Cloud, Cpu), Path.GetFileName(path));
        Assert.Equal(installer, File.ReadAllBytes(path));
        Assert.Equal(1.0, fractions[^1]);
        Assert.True(await updater.VerifyAsync(check.Update, path));

        File.WriteAllBytes(path, [.. installer, 0]);
        Assert.False(await updater.VerifyAsync(check.Update, path));
    }

    [WindowsFact]
    public async Task The_installed_release_and_older_ones_are_not_offered()
    {
        Publish("1.1.0");
        using var same = Installed("1.1.0");
        Assert.Equal(CheckResult.Current, (await same.CheckAsync()).Result);
        using var newer = Installed("1.10.0");
        Assert.Equal(CheckResult.Current, (await newer.CheckAsync()).Result);
        using var older = Installed("1.9.0");
        Publish("1.10.0");
        Assert.Equal(CheckResult.Available, (await older.CheckAsync()).Result);
    }

    [WindowsFact]
    public async Task A_skipped_release_is_offered_only_when_asked_for()
    {
        Publish("1.1.0");
        using (var updater = Installed("1.0.0"))
        {
            updater.Skip((await updater.CheckAsync()).Update!);
        }
        using var again = Installed("1.0.0");
        Assert.Equal(CheckResult.Skipped, (await again.CheckAsync()).Result);
        Assert.Equal(CheckResult.Available, (await again.CheckAsync(evenSkipped: true)).Result);
        Publish("1.2.0");
        Assert.Equal(CheckResult.Available, (await again.CheckAsync()).Result);
    }

    [WindowsFact]
    public async Task A_feed_that_was_changed_or_signed_with_another_key_is_refused()
    {
        Publish("1.1.0");
        var feed = Path.Combine(Dist("1.1.0"), UpdateFeed.Name(Cloud, Cpu));
        File.WriteAllText(feed, File.ReadAllText(feed).Replace("1.1.0", "9.9.9"));
        using var updater = Installed("1.0.0");
        Assert.Equal(CheckResult.Failed, (await updater.CheckAsync()).Result);
        Assert.True(updater.Due(DateTime.Now));

        Publish("1.2.0", signedWith: new SigningKey(Convert.ToBase64String(RandomNumberGenerator.GetBytes(32))));
        Assert.Equal(CheckResult.Failed, (await updater.CheckAsync()).Result);
    }

    [WindowsFact]
    public async Task An_installer_that_was_changed_is_refused_and_removed()
    {
        Publish("1.1.0");
        using var updater = Installed("1.0.0");
        var update = (await updater.CheckAsync()).Update!;
        File.WriteAllBytes(InstallerPath("1.1.0"), RandomNumberGenerator.GetBytes(200_000));

        var error = await Assert.ThrowsAsync<UpdateException>(() => updater.DownloadAsync(update));
        Assert.Equal(UpdateFailure.Signature, error.Why);
        Assert.Empty(Directory.EnumerateFiles(Path.Combine(root, "state", "downloads")));
    }

    [WindowsFact]
    public async Task A_release_without_this_feed_fails_the_check()
    {
        latest = "1.1.0";
        using var updater = Installed("1.0.0");
        Assert.Equal(CheckResult.Failed, (await updater.CheckAsync()).Result);
    }

    [Fact]
    public void The_private_key_is_a_32_byte_seed()
    {
        Assert.Throws<ArgumentException>(() => new SigningKey("not base64!"));
        Assert.Throws<ArgumentException>(() => new SigningKey(Convert.ToBase64String(new byte[96])));
        var seed = Convert.ToBase64String(RandomNumberGenerator.GetBytes(32));
        Assert.Equal(new SigningKey(seed).PublicKey, new SigningKey($" {seed}\n").PublicKey);
    }

    private sealed class Collect(List<double> into) : IProgress<double>
    {
        public void Report(double value) => into.Add(value);
    }

    public void Dispose()
    {
        server.Close();
        Directory.Delete(root, recursive: true);
    }
}
