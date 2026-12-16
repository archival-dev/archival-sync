using ArchivalSync.Model;
using ArchivalSync.Model.History;

namespace ArchivalSync.Core;

/// <summary>The copy for the codes in a state, as the web UI's views choose it.</summary>
public static class Words
{
    public static string Kind(Kind kind) => Copy.T($"kind.{Copy.Kebab(kind.ToString())}");

    public static string Notice(NoticeKind kind) => Copy.T($"notice.{Copy.Kebab(kind.ToString())}");

    /// <summary>How a synced folder last synced, or that it is syncing now; empty before it has.</summary>
    public static string Synced(Synced synced) =>
        synced.Removed ? Copy.T("nav.removed")
        : synced.Syncing ? (synced.Progress is { } progress ? Phase(progress) : Copy.T("nav.syncing"))
        : synced.Error is not null ? Copy.T("nav.sync-failed")
        : synced.AtMs is { } at ? Copy.T("nav.synced", ("time", Format.Time(at)))
        : "";

    /// <summary>Whether a folder's last sync failed or it was removed, even if a retry is running.</summary>
    public static bool Failed(Synced synced) => synced.Removed || synced.Error is not null;

    /// <summary>Whether a folder's status shows as a failure rather than a retry running.</summary>
    public static bool Failing(Synced synced) => Failed(synced) && !synced.Syncing;

    /// <summary>Why a folder's last sync failed; being removed is its own explanation.</summary>
    public static string? Reason(Synced synced) => synced.Removed ? null : synced.Error;

    /// <summary>What a running sync is doing.</summary>
    public static string Phase(SyncProgress progress) =>
        Copy.T($"sync.{Copy.Kebab(progress.Phase.ToString())}");

    /// <summary>How much a running sync has done, of how much.</summary>
    public static string Done(SyncProgress progress)
    {
        var parts = new List<string>();
        var done = Format.Bytes(progress.Bytes);
        if (progress.TotalBytes is { } bytes)
        {
            parts.Add(Copy.T("sync.bytes", ("done", done), ("total", Format.Bytes(bytes))));
        }
        else if (progress.Bytes > 0)
        {
            parts.Add(Copy.T("sync.bytes-so-far", ("done", done)));
        }
        if (progress.TotalFiles is { } files)
        {
            parts.Add(Copy.T("sync.files", ("done", progress.Files.ToString("N0")), ("total", files.ToString("N0"))));
        }
        return string.Join(" · ", parts);
    }

    /// <summary>How far along a running sync is, from 0 to 1, where there is a total to measure against.</summary>
    public static double? Fraction(SyncProgress progress) =>
        progress.TotalBytes is > 0 and var bytes ? Math.Min(1, (double)progress.Bytes / bytes.Value)
        : progress.TotalFiles is > 0 and var files ? Math.Min(1, (double)progress.Files / files.Value)
        : null;

    public static string Replaced(Replaced replaced)
    {
        var how = replaced.Kind switch
        {
            Model.History.Kind.Reset => "reset",
            Model.History.Kind.Promote => "promote",
            _ => "edit",
        };
        return Copy.T($"replaced.{how}", ("user", replaced.User), ("path", replaced.Path));
    }

    /// <summary>The question a confirmation asks.</summary>
    public static string Question(Confirmation confirming) => confirming switch
    {
        Confirmation.Reset c => Copy.T("confirm.reset", ("path", c.Path)),
        Confirmation.Promote c => Copy.T("confirm.promote", ("path", c.Path)),
        Confirmation.ResetFolder c => Copy.T("confirm.reset-folder", ("path", c.Path)),
        Confirmation.DeleteWithHistory { Folder: true } c =>
            Copy.T("confirm.delete-folder-with-history", ("path", c.Path)),
        Confirmation.DeleteWithHistory c => Copy.T("confirm.delete-with-history", ("path", c.Path)),
        Confirmation.RemoveFolder c => Copy.T("confirm.remove-folder", ("path", c.Path)),
        Confirmation.RemoveMember c => Copy.T("confirm.remove-member", ("email", c.Email)),
        Confirmation.RevokeDevice c => Copy.T("confirm.revoke-device", ("name", c.Name)),
        Confirmation.DeleteFolder c => Copy.T("confirm.delete-folder", ("name", c.Name)),
        Confirmation.LeaveFolder c => Copy.T("confirm.leave-folder", ("name", c.Name)),
        Confirmation.OfferOwnership c => Copy.T("confirm.offer-ownership", ("email", c.Email)),
        Confirmation.AcceptOwnership c => Copy.T("confirm.accept-ownership", ("name", c.Name)),
        Confirmation.DeleteAccount => Copy.T("confirm.delete-account"),
        _ => "",
    };

    /// <summary>What the person types before a confirmation goes ahead, where it asks for that.</summary>
    public static string? Typed(Confirmation confirming) =>
        confirming is Confirmation.DeleteFolder folder ? folder.Name : null;

    /// <summary>The badges a history row carries.</summary>
    public static IReadOnlyList<string> Pills(State state, Graph graph, Node node)
    {
        var pills = new List<string>();
        if (node.Head) pills.Add(Copy.T("graph.badge.head"));
        if (node.Tip) pills.Add(Copy.T("graph.badge.unmerged"));
        if (node.Detached) pills.Add(Copy.T("graph.badge.detached"));
        if (node.Deleted) pills.Add(Copy.T("graph.badge.purged"));
        if (!graph.Folder && state.Pins is { } pins && pins.TryGetValue(graph.Path, out var held) && held == node.Id)
        {
            pills.Add(Copy.T("graph.badge.checked-out"));
        }
        return pills;
    }

    /// <summary>What a history row says beside its kind: files changed, a size, or deleted.</summary>
    public static string RowDetail(Graph graph, Node node) =>
        graph.Folder ? Copy.T("graph.row.files", ("count", node.Paths))
        : node.Size is { } size ? Format.Bytes(size)
        : Copy.T("graph.row.deleted");

    /// <summary>The lines of "Plan and storage": name, usage, bill (paid plans), standing (when not ok).</summary>
    public static (string Name, string Usage, string? Bill, string? Standing) Plan(Billing billing)
    {
        var paid = billing.Plan == Model.Plan.Paid;
        var stored = Format.Bytes(billing.Bytes);
        var total = Format.Money(billing.BillCents);
        var name = Copy.T($"settings.plan.{Copy.Kebab(billing.Plan.ToString())}");
        var usage = paid
            ? Copy.T("settings.plan.usage.paid", ("stored", stored), ("included", Format.Bytes(billing.IncludedBytes)))
            : Copy.T("settings.plan.usage.free", ("stored", stored), ("limit", Format.Bytes(billing.FreeBytes)));
        string? bill = null;
        if (paid)
        {
            bill = billing.ExtraBlocks == 0
                ? Copy.T("settings.plan.bill", ("total", total))
                : Copy.T("settings.plan.bill.extra", ("total", total), ("blocks", billing.ExtraBlocks),
                    ("size", Format.Bytes(billing.BlockBytes)));
        }
        var standing = billing.Standing == Model.Standing.Ok
            ? null
            : Copy.T($"settings.plan.standing.{Copy.Kebab(billing.Standing.ToString())}");
        return (name, usage, bill, standing);
    }
}
