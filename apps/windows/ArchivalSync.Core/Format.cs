using System.Globalization;

namespace ArchivalSync.Core;

/// <summary>Bytes, money and times as the web UI's <c>format.ts</c> writes them.</summary>
public static class Format
{
    private static readonly string[] Units = ["B", "kB", "MB", "GB", "TB"];
    private static readonly CultureInfo Dollars = CultureInfo.GetCultureInfo("en-US");

    /// <summary>A size in decimal units: no decimals in bytes or from 100 up, else one at most.</summary>
    public static string Bytes(ulong count, IFormatProvider? culture = null)
    {
        var unit = 0;
        var value = (double)count;
        while (value >= 1000 && unit < Units.Length - 1)
        {
            value /= 1000;
            unit += 1;
        }
        var digits = unit == 0 || value >= 100 ? "0" : "0.#";
        return $"{value.ToString(digits, culture ?? CultureInfo.CurrentCulture)} {Units[unit]}";
    }

    /// <summary>Cents as US dollars.</summary>
    public static string Money(ulong cents) => (cents / 100m).ToString("C", Dollars);

    public static DateTime Local(ulong ms) => DateTimeOffset.FromUnixTimeMilliseconds((long)ms).LocalDateTime;

    /// <summary>A moment: the date and the time, short.</summary>
    public static string Time(ulong ms) => Local(ms).ToString("g", CultureInfo.CurrentCulture);

    /// <summary>From one moment to another, the date once where both fall on the same day.</summary>
    public static string Span(ulong firstMs, ulong lastMs)
    {
        var (first, last) = (Local(firstMs), Local(lastMs));
        if (first == last)
        {
            return Time(firstMs);
        }
        var to = first.Date == last.Date ? last.ToString("t", CultureInfo.CurrentCulture) : Time(lastMs);
        return $"{Time(firstMs)} – {to}";
    }

    public static string ShortHash(string hash) => hash.Length > 10 ? hash[..10] : hash;
}
