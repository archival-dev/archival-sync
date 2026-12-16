using System.Text.RegularExpressions;
using ArchivalSync.Model;
using ArchivalSync.Model.History;

namespace ArchivalSync.Core.Tests;

public class CopyTests
{
    [Fact]
    public void Tokens_are_replaced_and_unknown_ones_left()
    {
        Assert.Equal("Synced 3pm", Copy.T("nav.synced", ("time", "3pm")));
        Assert.Equal("Synced {time}", Copy.T("nav.synced"));
    }

    [Fact]
    public void The_first_form_is_used_only_for_one()
    {
        Assert.Equal("1 change", Copy.T("activity.session.changes", ("count", 1)));
        Assert.Equal("2 changes", Copy.T("activity.session.changes", ("count", 2)));
        Assert.Equal("0 changes", Copy.T("activity.session.changes", ("count", 0u)));
        Assert.Equal("1 file", Copy.T("graph.row.files", ("count", 1u)));
    }

    [Fact]
    public void A_missing_key_shows_itself()
    {
        Assert.Equal("no.such.key", Copy.T("no.such.key"));
    }

    [Fact]
    public void A_retry_shows_as_syncing_and_keeps_why_the_last_sync_failed()
    {
        var failed = new Synced(false, 1, "access denied", false, null);
        Assert.Equal("Sync failed", Words.Synced(failed));
        Assert.True(Words.Failing(failed));

        var retrying = new Synced(true, 1, "access denied", false, null);
        Assert.Equal("Syncing…", Words.Synced(retrying));
        Assert.False(Words.Failing(retrying));
        Assert.True(Words.Failed(retrying));
        Assert.Equal("access denied", Words.Reason(retrying));

        Assert.Null(Words.Reason(new Synced(false, 1, "forbidden", true, null)));
    }

    [Fact]
    public void Codes_are_kebab_case()
    {
        Assert.Equal("over-free-limit", Copy.Kebab(nameof(Standing.OverFreeLimit)));
        Assert.Equal("folder-overlaps", Copy.Kebab(nameof(NoticeKind.FolderOverlaps)));
        Assert.Equal("edit", Copy.Kebab(nameof(Kind.Edit)));
    }

    [Fact]
    public void Every_code_the_state_carries_has_copy()
    {
        var keys = new List<string>();
        keys.AddRange(Enum.GetNames<NoticeKind>().Select(n => $"notice.{Copy.Kebab(n)}"));
        keys.AddRange(Enum.GetNames<Kind>().Select(n => $"kind.{Copy.Kebab(n)}"));
        keys.AddRange(Enum.GetNames<Plan>().Select(n => $"settings.plan.{Copy.Kebab(n)}"));
        keys.AddRange(Enum.GetNames<Standing>().Where(n => n != nameof(Standing.Ok))
            .Select(n => $"settings.plan.standing.{Copy.Kebab(n)}"));
        keys.AddRange(typeof(Confirmation).GetNestedTypes().Select(t => $"confirm.{Copy.Kebab(t.Name)}"));
        Assert.Equal([], keys.Where(key => !Copy.Has(key)));
    }

    /// <summary>The C# and XAML of the app, found from the test's output folder.</summary>
    private static IEnumerable<string> AppSources()
    {
        var dir = new DirectoryInfo(AppContext.BaseDirectory);
        while (dir is not null && !File.Exists(Path.Combine(dir.FullName, "ArchivalSync.sln")))
        {
            dir = dir.Parent;
        }
        Assert.NotNull(dir);
        foreach (var project in new[] { "ArchivalSync.App", "ArchivalSync.Core" })
        {
            var root = Path.Combine(dir.FullName, project);
            foreach (var file in Directory.EnumerateFiles(root, "*.*", SearchOption.AllDirectories))
            {
                var generated = file.Contains($"{Path.DirectorySeparatorChar}Generated{Path.DirectorySeparatorChar}")
                    || file.Contains($"{Path.DirectorySeparatorChar}obj{Path.DirectorySeparatorChar}")
                    || file.Contains($"{Path.DirectorySeparatorChar}bin{Path.DirectorySeparatorChar}");
                if (!generated && (file.EndsWith(".cs") || file.EndsWith(".xaml")))
                {
                    yield return file;
                }
            }
        }
    }

    [Fact]
    public void Every_key_the_app_names_is_in_en_json()
    {
        // XAML names keys in the markup extension; C# passes them as literals, sometimes chosen by
        // a condition, so every dotted literal starting with a family of en.json counts.
        var families = Copy.Keys.Keys.Select(key => key.Split('.')[0]).ToHashSet();
        var markup = new Regex(@"\{copy:T Key=([\w.\-]+)\}");
        var literal = new Regex(@"""([a-z]+(?:\.[a-z0-9\-]+)+)""");
        var used = new List<string>();
        foreach (var file in AppSources())
        {
            var text = File.ReadAllText(file);
            var pattern = file.EndsWith(".xaml") ? markup : literal;
            foreach (Match match in pattern.Matches(text))
            {
                var key = match.Groups[1].Value;
                if (families.Contains(key.Split('.')[0]))
                {
                    used.Add(key);
                }
            }
        }
        Assert.NotEmpty(used);
        Assert.Contains("nav.activity", used);
        Assert.Equal([], used.Distinct().Where(key => !Copy.Has(key)));
    }

    [Fact]
    public void A_sync_in_progress_says_what_it_is_doing_and_how_far_it_has_got()
    {
        var progress = new SyncProgress(SyncPhase.Uploading, 500_000_000, 2_000_000_000, 1_200, 83_080, "Artist/Album/01.flac");
        var syncing = new Synced(true, null, null, false, progress);
        Assert.Equal("Uploading…", Words.Synced(syncing));
        Assert.Equal(0.25, Words.Fraction(progress));
        Assert.Contains("of", Words.Done(progress));

        var downloading = new SyncProgress(SyncPhase.Downloading, 10, null, 0, null, null);
        Assert.Null(Words.Fraction(downloading));
    }
}
