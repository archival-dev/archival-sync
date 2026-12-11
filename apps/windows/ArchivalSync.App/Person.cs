using Windows.Win32;
using Windows.Win32.NetworkManagement.NetManagement;
using Windows.Win32.Security.Authentication.Identity;

namespace ArchivalSync.App;

/// <summary>Who is signed in to Windows.</summary>
internal static unsafe class Person
{
    /// <summary>
    /// The person's display name where Windows has one: the directory's name for a domain account,
    /// else the full name on the local account (which a Microsoft account fills in), else the
    /// account name.
    /// </summary>
    public static string DisplayName()
    {
        Span<char> buffer = stackalloc char[256];
        uint size = (uint)buffer.Length;
        if (PInvoke.GetUserNameEx(EXTENDED_NAME_FORMAT.NameDisplay, buffer, ref size) && size > 0)
        {
            return new string(buffer[..(int)size]);
        }
        var account = Environment.UserName;
        byte* info = null;
        try
        {
            fixed (char* name = account)
            {
                if (PInvoke.NetUserGetInfo(null, name, 10, &info) == 0 && info is not null)
                {
                    var full = new string(((USER_INFO_10*)info)->usri10_full_name.Value);
                    if (full.Trim().Length > 0)
                    {
                        return full.Trim();
                    }
                }
            }
        }
        finally
        {
            if (info is not null)
            {
                PInvoke.NetApiBufferFree(info);
            }
        }
        return account;
    }
}
