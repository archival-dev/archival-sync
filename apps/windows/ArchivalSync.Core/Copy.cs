using System.Globalization;
using System.Reflection;
using System.Text.Json;
using System.Text.RegularExpressions;

namespace ArchivalSync.Core;

/// <summary>
/// The words the app shows, from <c>apps/ui/copy/en.json</c>. A port of the web UI's <c>t()</c>:
/// each <c>{name}</c> is replaced from the values given, an unknown token is left in place, and
/// copy written <c>one | other</c> uses its first form only when <c>count</c> is 1.
/// </summary>
public static partial class Copy
{
    private static readonly Lazy<IReadOnlyDictionary<string, string>> Table = new(Load);

    /// <summary>Every key and its copy.</summary>
    public static IReadOnlyDictionary<string, string> Keys => Table.Value;

    private static IReadOnlyDictionary<string, string> Load()
    {
        using var stream = Assembly.GetExecutingAssembly().GetManifestResourceStream("en.json")
            ?? throw new InvalidOperationException("en.json is not embedded");
        return JsonSerializer.Deserialize<Dictionary<string, string>>(stream)
            ?? throw new InvalidOperationException("en.json is empty");
    }

    public static bool Has(string key) => Table.Value.ContainsKey(key);

    /// <summary>The copy for <paramref name="key"/>; the key itself where there is none.</summary>
    public static string T(string key, params (string Name, object Value)[] values)
    {
        if (!Table.Value.TryGetValue(key, out var copy))
        {
            return key;
        }
        var forms = copy.Split(" | ");
        var one = values.Any(v => v.Name == "count" && IsOne(v.Value));
        var form = forms.Length == 2 && !one ? forms[1] : forms[0];
        return Token().Replace(form, match =>
        {
            var name = match.Groups[1].Value;
            foreach (var (n, value) in values)
            {
                if (n == name)
                {
                    return Convert.ToString(value, CultureInfo.CurrentCulture) ?? "";
                }
            }
            return match.Value;
        });
    }

    private static bool IsOne(object value) => value switch
    {
        int i => i == 1,
        uint u => u == 1,
        long l => l == 1,
        ulong ul => ul == 1,
        _ => false,
    };

    [GeneratedRegex(@"\{(\w+)\}")]
    private static partial Regex Token();

    /// <summary>A kebab-case code from a C# enum name, as the copy keys spell it.</summary>
    public static string Kebab(string name) =>
        KebabBoundary().Replace(name, "$1-$2").ToLowerInvariant();

    [GeneratedRegex("([a-z0-9])([A-Z])")]
    private static partial Regex KebabBoundary();
}
