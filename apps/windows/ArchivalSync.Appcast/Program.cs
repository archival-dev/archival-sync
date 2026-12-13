using System.Reflection;
using ArchivalSync.Appcast;
using ArchivalSync.Core;

// ArchivalSync.Appcast <dist> <version> [--cloud]
// Signs each installer of the edition found in <dist> with SPARKLE_ED_PRIVATE_KEY and writes its feed there.

if (args.Length < 2)
{
    Console.Error.WriteLine("usage: ArchivalSync.Appcast <dist> <version> [--cloud]");
    return 2;
}
var dist = args[0];
var version = args[1];
var cloud = args.Skip(2).Contains("--cloud");

try
{
    var seed = Environment.GetEnvironmentVariable("SPARKLE_ED_PRIVATE_KEY");
    if (string.IsNullOrWhiteSpace(seed))
    {
        throw new ArgumentException("SPARKLE_ED_PRIVATE_KEY is not set");
    }
    var key = new SigningKey(seed);
    var expected = UpdateFeed.Setting(Assembly.GetExecutingAssembly(), "UpdatePublicKey").Trim();
    if (key.PublicKey != expected)
    {
        throw new ArgumentException(
            $"SPARKLE_ED_PRIVATE_KEY signs for the public key {key.PublicKey}, but UpdatePublicKey in Directory.Build.props is \"{expected}\": no installed app would accept these feeds");
    }
    var cpus = UpdateFeed.Cpus.Where(cpu => File.Exists(Path.Combine(dist, UpdateFeed.Installer(cloud, cpu)))).ToList();
    if (cpus.Count == 0)
    {
        throw new ArgumentException($"no {UpdateFeed.Installer(cloud, "<arch>")} in {dist}");
    }
    foreach (var cpu in cpus)
    {
        Console.WriteLine($"    {Feed.Write(dist, version, cloud, cpu, key)}");
    }
    return 0;
}
catch (ArgumentException error)
{
    Console.Error.WriteLine($"appcast: {error.Message}");
    return 1;
}
