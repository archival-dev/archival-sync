using System.Text;
using ArchivalSync.Core;
using Chaos.NaCl;
using NetSparkleUpdater;
using NetSparkleUpdater.AppCastHandlers;

namespace ArchivalSync.Appcast;

/// <summary>
/// The Ed25519 key the feeds are signed with, from its 32-byte seed in base64: the private key
/// as Sparkle's <c>generate_keys -x</c> exports it, so macOS and Windows can share one key.
/// </summary>
public sealed class SigningKey
{
    private readonly byte[] secret;

    public SigningKey(string seed)
    {
        byte[] bytes;
        try
        {
            bytes = Convert.FromBase64String(seed.Trim());
        }
        catch (FormatException)
        {
            throw new ArgumentException("the private key is not base64");
        }
        if (bytes.Length != 32)
        {
            throw new ArgumentException($"the private key is {bytes.Length} bytes; it must be a 32-byte seed");
        }
        Ed25519.KeyPairFromSeed(out var publicKey, out secret, bytes);
        PublicKey = Convert.ToBase64String(publicKey);
    }

    public string PublicKey { get; }

    public string Sign(byte[] data) => Convert.ToBase64String(Ed25519.Sign(data, secret));
}

public static class Feed
{
    /// <summary>
    /// Writes the feed for one installer in <paramref name="dist"/>, and the feed's own signature
    /// beside it as <c>.signature</c>. The feed offers the installer where the release tagged
    /// <c>v&lt;version&gt;</c> will hold it. Returns the feed's path.
    /// </summary>
    public static string Write(string dist, string version, bool cloud, string cpu, SigningKey key,
        string releases = UpdateFeed.Releases)
    {
        var installer = File.ReadAllBytes(Path.Combine(dist, UpdateFeed.Installer(cloud, cpu)));
        var item = new AppCastItem
        {
            Title = $"{Copy.T("app.name")} {version}",
            Version = version,
            ShortVersion = version,
            ReleaseNotesLink = UpdateFeed.Notes(version),
            PublicationDate = DateTime.Now,
            DownloadLink = UpdateFeed.Download(version, cloud, cpu, releases),
            DownloadSignature = key.Sign(installer),
            UpdateSize = installer.Length,
            OperatingSystem = "windows",
        };
        var generator = new XMLAppCastGenerator { OutputSignatureAttribute = XMLAppCastGenerator.Ed25519SignatureAttribute };
        var cast = new AppCast { Title = Copy.T("app.name"), Link = UpdateFeed.Releases, Language = "en", Items = [item] };
        // The app verifies the signature over the feed's text as UTF-8, so no byte order mark.
        var bytes = new UTF8Encoding(false).GetBytes(generator.SerializeAppCast(cast));
        var path = Path.Combine(dist, UpdateFeed.Name(cloud, cpu));
        File.WriteAllBytes(path, bytes);
        File.WriteAllText(path + ".signature", key.Sign(bytes));
        return path;
    }
}
