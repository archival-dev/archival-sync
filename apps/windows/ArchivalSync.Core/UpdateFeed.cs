using System.Reflection;
using System.Runtime.InteropServices;

namespace ArchivalSync.Core;

/// <summary>
/// Where an installed app finds its updates. Each edition and architecture follows a feed of its
/// own, attached to the latest published GitHub release, so an app is only ever offered the
/// installer it came from.
/// </summary>
public static class UpdateFeed
{
    public const string Releases = "https://github.com/archival-dev/archival-sync/releases";

    /// <summary>The architectures build.ps1 makes an installer for.</summary>
    public static readonly IReadOnlyList<string> Cpus = ["x64", "arm64"];

    /// <summary>An architecture as build.ps1 names it; null for one the app is not built for.</summary>
    public static string? Cpu(Architecture architecture) => architecture switch
    {
        Architecture.X64 => "x64",
        Architecture.Arm64 => "arm64",
        _ => null,
    };

    public static string Installer(bool cloud, string cpu) => $"ArchivalSync-{(cloud ? "cloud-" : "")}{cpu}-setup.exe";

    public static string Name(bool cloud, string cpu) => $"appcast-{(cloud ? "cloud-" : "")}windows-{cpu}.xml";

    /// <summary>The feed of the latest release that is published and not a prerelease.</summary>
    public static string Url(bool cloud, string cpu, string releases = Releases) =>
        $"{releases}/latest/download/{Name(cloud, cpu)}";

    /// <summary>The installer on the release tagged for a version.</summary>
    public static string Download(string version, bool cloud, string cpu, string releases = Releases) =>
        $"{releases}/download/v{version}/{Installer(cloud, cpu)}";

    public static string Notes(string version) => $"{Releases}/tag/v{version}";

    /// <summary>The version an assembly was built as, without the commit the SDK may append.</summary>
    public static string Version(Assembly assembly)
    {
        var version = assembly.GetCustomAttribute<AssemblyInformationalVersionAttribute>()?.InformationalVersion
            ?? assembly.GetName().Version?.ToString(3)
            ?? "0.0.0";
        return version.Split('+')[0];
    }

    /// <summary>A value build.ps1 or Directory.Build.props gave the assembly; empty where it gave none.</summary>
    public static string Setting(Assembly assembly, string name) =>
        assembly.GetCustomAttributes<AssemblyMetadataAttribute>().FirstOrDefault(a => a.Key == name)?.Value ?? "";
}
