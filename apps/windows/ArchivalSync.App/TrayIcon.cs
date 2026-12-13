using System.Runtime.InteropServices;
using Windows.Win32;
using Windows.Win32.Foundation;
using Windows.Win32.UI.Shell;
using Windows.Win32.UI.WindowsAndMessaging;

namespace ArchivalSync.App;

/// <summary>
/// The notification-area icon, through <c>Shell_NotifyIcon</c>: WinUI 3 has none. A hidden window
/// on the UI thread takes its clicks; a left click opens the main window and a right click shows
/// a native menu. The icon is added again when Explorer restarts. When Windows ends the session
/// or Restart Manager closes the app for an installer, it runs <c>ending</c>.
/// </summary>
// WNDCLASSEXW holds the window procedure delegate, which "procedure" keeps alive.
#pragma warning disable CS8500
public sealed unsafe class TrayIcon : IDisposable
{
    private const uint Callback = PInvoke.WM_APP + 1;
    private const uint IconId = 1;

    /// <summary>A line between menu items.</summary>
    public static readonly (string Label, Action? Act) Separator = ("", null);

    private readonly Action open;
    private readonly Action ending;
    private readonly string tooltip;
    private readonly WNDPROC procedure;
    private readonly uint taskbarCreated;
    private readonly HICON icon;
    private HWND window;

    public TrayIcon(string iconPath, string tooltip, (string Label, Action? Act)[] items, Action open, Action ending)
    {
        Items = items;
        this.open = open;
        this.ending = ending;
        this.tooltip = tooltip;
        procedure = Procedure;
        taskbarCreated = PInvoke.RegisterWindowMessage("TaskbarCreated");

        var module = PInvoke.GetModuleHandle((PCWSTR)null);
        var className = "ArchivalSyncTray";
        fixed (char* name = className)
        {
            var windowClass = new WNDCLASSEXW
            {
                cbSize = (uint)sizeof(WNDCLASSEXW),
                lpfnWndProc = procedure,
                hInstance = (HINSTANCE)module.Value,
                lpszClassName = name,
            };
            PInvoke.RegisterClassEx(windowClass);
            window = PInvoke.CreateWindowEx(0, name, name, 0, 0, 0, 0, 0, HWND.Null, HMENU.Null,
                (HINSTANCE)module.Value, null);
        }

        var size = PInvoke.GetSystemMetrics(SYSTEM_METRICS_INDEX.SM_CXSMICON);
        fixed (char* path = iconPath)
        {
            icon = (HICON)(nint)PInvoke.LoadImage(HINSTANCE.Null, path, GDI_IMAGE_TYPE.IMAGE_ICON, size, size,
                IMAGE_FLAGS.LR_LOADFROMFILE).Value;
        }
        Add();
    }

    /// <summary>The menu, top to bottom.</summary>
    public (string Label, Action? Act)[] Items { get; set; }

    private NOTIFYICONDATAW Data()
    {
        var data = new NOTIFYICONDATAW
        {
            cbSize = (uint)sizeof(NOTIFYICONDATAW),
            hWnd = window,
            uID = IconId,
            uFlags = NOTIFY_ICON_DATA_FLAGS.NIF_MESSAGE | NOTIFY_ICON_DATA_FLAGS.NIF_ICON | NOTIFY_ICON_DATA_FLAGS.NIF_TIP,
            uCallbackMessage = Callback,
            hIcon = icon,
        };
        data.szTip = tooltip;
        return data;
    }

    private void Add() => PInvoke.Shell_NotifyIcon(NOTIFY_ICON_MESSAGE.NIM_ADD, Data());

    private LRESULT Procedure(HWND hwnd, uint message, WPARAM wParam, LPARAM lParam)
    {
        if (message == Callback)
        {
            switch ((uint)lParam.Value)
            {
                case PInvoke.WM_LBUTTONUP:
                    open();
                    break;
                case PInvoke.WM_RBUTTONUP:
                case PInvoke.WM_CONTEXTMENU:
                    ShowMenu();
                    break;
            }
            return new LRESULT(0);
        }
        if (message == taskbarCreated && taskbarCreated != 0)
        {
            Add();
        }
        if (message == PInvoke.WM_ENDSESSION && wParam.Value != 0)
        {
            ending();
            return new LRESULT(0);
        }
        return PInvoke.DefWindowProc(hwnd, message, wParam, lParam);
    }

    private void ShowMenu()
    {
        var items = Items;
        var menu = PInvoke.CreatePopupMenu();
        for (var i = 0; i < items.Length; i++)
        {
            if (items[i].Act is null)
            {
                PInvoke.AppendMenu(menu, MENU_ITEM_FLAGS.MF_SEPARATOR, 0, (char*)null);
                continue;
            }
            fixed (char* label = items[i].Label)
            {
                PInvoke.AppendMenu(menu, MENU_ITEM_FLAGS.MF_STRING, (nuint)(i + 1), label);
            }
        }
        PInvoke.GetCursorPos(out var at);
        // The menu closes when the person clicks elsewhere only if this window is in front.
        PInvoke.SetForegroundWindow(window);
        var chosen = PInvoke.TrackPopupMenuEx(menu,
            (uint)(TRACK_POPUP_MENU_FLAGS.TPM_RETURNCMD | TRACK_POPUP_MENU_FLAGS.TPM_RIGHTBUTTON),
            at.X, at.Y, window, (TPMPARAMS*)null);
        PInvoke.PostMessage(window, PInvoke.WM_NULL, default, default);
        PInvoke.DestroyMenu(menu);
        if (chosen.Value > 0 && chosen.Value <= items.Length)
        {
            items[chosen.Value - 1].Act?.Invoke();
        }
    }

    public void Dispose()
    {
        if (window.IsNull)
        {
            return;
        }
        PInvoke.Shell_NotifyIcon(NOTIFY_ICON_MESSAGE.NIM_DELETE, Data());
        PInvoke.DestroyIcon(icon);
        PInvoke.DestroyWindow(window);
        window = HWND.Null;
        GC.KeepAlive(procedure);
    }
}
