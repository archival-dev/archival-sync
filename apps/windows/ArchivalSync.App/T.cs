using ArchivalSync.Core;
using Microsoft.UI.Xaml.Markup;

namespace ArchivalSync.App;

/// <summary>Copy in XAML: <c>{copy:T Key=nav.activity}</c>, from <c>en.json</c>.</summary>
[MarkupExtensionReturnType(ReturnType = typeof(string))]
public sealed partial class T : MarkupExtension
{
    public string Key { get; set; } = "";

    protected override object ProvideValue() => Copy.T(Key);
}
