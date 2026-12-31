# The test user's eyes and hands on Windows, for all test copies at once: windows.mjs starts it and asks, one line of JSON
# each way. It sees only windows and menus of processes named like a test copy.

param([Parameter(Mandatory)][string]$Prefix, [Parameter(Mandatory)][string]$Browser)

$ErrorActionPreference = "Stop"

# WebView2 ignores its variables then, and Lootnap would look for the real stores.
$user = [Security.Principal.WindowsPrincipal][Security.Principal.WindowsIdentity]::GetCurrent()
if ($user.IsInRole([Security.Principal.WindowsBuiltInRole]::Administrator)) {
    throw "not with an administrator's rights, see as-user.ps1"
}

# What a test copy finds in place of the system's rundll32, which it opens pages in the browser with.
Add-Type -OutputType ConsoleApplication -OutputAssembly $Browser -TypeDefinition @'
using System;
using System.Net.Sockets;
using System.Text;

static class Browser {
    static void Main(string[] arguments) {
        string page = arguments[arguments.Length - 1];
        using (TcpClient user = new TcpClient("127.0.0.1", int.Parse(Environment.GetEnvironmentVariable("FAKE_STORE_USER_PORT")))) {
            byte[] line = Encoding.UTF8.GetBytes("{\"opened\":\"" + page + "\"}\n");
            user.GetStream().Write(line, 0, line.Length);
        }
    }
}
'@

Add-Type -ReferencedAssemblies System.Web.Extensions, System.Management -TypeDefinition @'
using System;
using System.Collections.Generic;
using System.Diagnostics;
using System.Linq;
using System.Management;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

public static class Hands {
    delegate bool OnWindow(IntPtr window, IntPtr data);
    [StructLayout(LayoutKind.Sequential)] struct Point { public int X, Y; }
    delegate IntPtr Procedure(IntPtr window, uint message, IntPtr first, IntPtr second);
    [StructLayout(LayoutKind.Sequential)] struct CopyData { public IntPtr Kind; public int Size; public IntPtr Data; }
    [StructLayout(LayoutKind.Sequential)] struct Message { public IntPtr Window; public uint Kind; public IntPtr First, Second; public uint Time; public Point Point; }
    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)] struct WindowClass {
        public uint Style; public Procedure Procedure; public int ClassExtra, WindowExtra;
        public IntPtr Instance, Icon, Cursor, Background; public string Menu, Name;
    }
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern ushort RegisterClass(ref WindowClass made);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr CreateWindowEx(uint more, string name, string title, uint style, int left, int top, int width, int height, IntPtr parent, IntPtr menu, IntPtr instance, IntPtr data);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern IntPtr DefWindowProc(IntPtr window, uint message, IntPtr first, IntPtr second);
    [DllImport("user32")] static extern int GetMessage(out Message message, IntPtr window, uint from, uint to);
    [DllImport("user32")] static extern IntPtr DispatchMessage(ref Message message);
    [DllImport("user32")] static extern bool EnumWindows(OnWindow found, IntPtr data);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32")] static extern bool IsIconic(IntPtr window);
    [DllImport("user32")] static extern bool ShowWindowAsync(IntPtr window, int how);
    [DllImport("user32")] static extern bool SetForegroundWindow(IntPtr window);
    [DllImport("user32")] static extern IntPtr GetForegroundWindow();
    [DllImport("user32")] static extern int GetWindowLong(IntPtr window, int index);
    [DllImport("user32")] static extern bool ClientToScreen(IntPtr window, ref Point point);
    [DllImport("user32")] static extern bool PostMessage(IntPtr window, uint message, IntPtr first, IntPtr second);
    [DllImport("user32")] static extern IntPtr SendMessageTimeout(IntPtr window, uint message, IntPtr first, IntPtr second, uint flags, uint ms, out IntPtr result);
    [DllImport("user32")] static extern int GetMenuItemCount(IntPtr menu);
    [DllImport("user32")] static extern uint GetMenuState(IntPtr menu, uint item, uint flags);
    [DllImport("user32")] static extern uint GetMenuItemID(IntPtr menu, int item);
    [DllImport("user32")] static extern IntPtr GetSubMenu(IntPtr menu, int item);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetMenuString(IntPtr menu, uint item, StringBuilder text, int size, uint flags);

    [DllImport("user32")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);
    [DllImport("user32")] static extern void mouse_event(uint flags, uint right, uint down, uint data, UIntPtr extra);

    const uint BY_POSITION = 0x400, GREYED = 0x1 | 0x2, CHECKED = 0x8, SEPARATOR = 0x800;
    const int SW_MINIMIZE = 6, SW_RESTORE = 9;
    const uint WM_CLOSE = 0x10, WM_CANCELMODE = 0x1F, WM_COPYDATA = 0x4A, WM_COMMAND = 0x111, WM_RBUTTONUP = 0x205, MN_GETHMENU = 0x1E1;
    /// From the tray-icon crate: what the taskbar sends it for its icon.
    const uint WM_USER_TRAYICON = 6002;

    static string prefix;
    /// Kept, or it would be cleaned up while Windows still calls it.
    static readonly Procedure taskbarProcedure = Taskbar;
    static readonly Dictionary<int, string> commands = new Dictionary<int, string>();

    static List<IntPtr> WindowsOf(int pid) {
        List<IntPtr> all = new List<IntPtr>();
        EnumWindows((window, data) => {
            uint owner;
            GetWindowThreadProcessId(window, out owner);
            if (owner == pid) all.Add(window);
            return true;
        }, IntPtr.Zero);
        return all;
    }

    static string ClassOf(IntPtr window) {
        StringBuilder name = new StringBuilder(256);
        GetClassName(window, name, name.Capacity);
        return name.ToString();
    }

    static object Processes() {
        List<object> all = new List<object>();
        List<int> seen = new List<int>();
        foreach (Process process in Process.GetProcesses()) {
            using (process) {
                if (!process.ProcessName.StartsWith(prefix)) continue;
                seen.Add(process.Id);
                string command;
                if (!commands.TryGetValue(process.Id, out command)) {
                    string query = "SELECT CommandLine FROM Win32_Process WHERE ProcessId = " + process.Id;
                    using (ManagementObjectSearcher search = new ManagementObjectSearcher(query))
                        foreach (ManagementBaseObject one in search.Get()) command = one["CommandLine"] as string;
                    // None yet while it starts, and none any more when it has ended: the next look asks again.
                    if (command == null) continue;
                    commands[process.Id] = command;
                }
                all.Add(new { pid = process.Id, name = process.ProcessName, command });
            }
        }
        // Windows soon gives the id of one that has ended to another.
        foreach (int gone in commands.Keys.Except(seen).ToList()) commands.Remove(gone);
        return all;
    }

    static object Windows(int pid) {
        return WindowsOf(pid).Where(window => IsWindowVisible(window) && ClassOf(window) != "#32768").Select(window => {
            StringBuilder title = new StringBuilder(1024);
            GetWindowText(window, title, title.Capacity);
            Point corner = new Point();
            ClientToScreen(window, ref corner);
            return new {
                id = window.ToInt64(), title = title.ToString(), isVisible = !IsIconic(window) && title.Length > 0,
                isFocused = GetForegroundWindow() == window, isOnTop = (GetWindowLong(window, -20) & 0x8) != 0,
                left = corner.X, top = corner.Y,
            };
        }).ToList();
    }

    static List<Dictionary<string, object>> Items(IntPtr menu) {
        List<Dictionary<string, object>> items = new List<Dictionary<string, object>>();
        for (int at = 0; at < GetMenuItemCount(menu); at++) {
            uint state = GetMenuState(menu, (uint)at, BY_POSITION);
            IntPtr below = GetSubMenu(menu, at);
            // With items below, the state's upper part is their number.
            if (below == IntPtr.Zero && (state & SEPARATOR) != 0) continue;
            StringBuilder label = new StringBuilder(1024);
            GetMenuString(menu, (uint)at, label, label.Capacity, BY_POSITION);
            Dictionary<string, object> item = new Dictionary<string, object>();
            // What follows a tab is its shortcut, and a single & marks its letter.
            item["label"] = label.ToString().Split('\t')[0].Replace("&&", "\0").Replace("&", "").Replace("\0", "&");
            item["isEnabled"] = (state & GREYED) == 0;
            item["isChecked"] = (state & CHECKED) != 0;
            item["command"] = GetMenuItemID(menu, at);
            item["items"] = below == IntPtr.Zero ? new List<Dictionary<string, object>>() : Items(below);
            items.Add(item);
        }
        return items;
    }

    /// What programs find in place of the system's taskbar: a menu opens only for an icon that has a place in one.
    static IntPtr Taskbar(IntPtr window, uint message, IntPtr first, IntPtr second) {
        if (message != WM_COPYDATA) return DefWindowProc(window, message, first, second);
        CopyData said = (CopyData)Marshal.PtrToStructure(second, typeof(CopyData));
        // 1: an icon comes, changes or goes. 3: where it is, once for each of two corners. Any place will do.
        return said.Kind == (IntPtr)1 ? (IntPtr)1 : said.Kind == (IntPtr)3 ? (IntPtr)0x200020 : IntPtr.Zero;
    }

    /// Lootnap tells what it was not asked for only while somebody uses the keyboard or the mouse. A move by nothing counts for Windows,
    /// except while a window with more rights than this is in front (../as-user.ps1).
    static void UseMouse() {
        for (;; Thread.Sleep(15000)) mouse_event(1, 0, 0, 0, UIntPtr.Zero);
    }

    static void BeTaskbar() {
        WindowClass taskbar = new WindowClass { Procedure = taskbarProcedure, Name = "Shell_TrayWnd" };
        RegisterClass(ref taskbar);
        CreateWindowEx(0, taskbar.Name, "", 0, 0, 0, 0, 0, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero, IntPtr.Zero);
        Message message;
        while (GetMessage(out message, IntPtr.Zero, 0, 0) > 0) DispatchMessage(ref message);
    }

    /// Opens the menu as a right-click on the icon does, reads it and closes it again.
    static List<Dictionary<string, object>> Menu(int pid, IntPtr icon) {
        for (int tries = 0; tries < 60; tries++) {
            // Lost if the taskbar asked for the icon's place was one of a case that ended just then.
            if (tries % 20 == 0) PostMessage(icon, WM_USER_TRAYICON, IntPtr.Zero, (IntPtr)WM_RBUTTONUP);
            Thread.Sleep(50);
            IntPtr popup = WindowsOf(pid).FirstOrDefault(window => IsWindowVisible(window) && ClassOf(window) == "#32768");
            if (popup == IntPtr.Zero) continue;
            IntPtr menu;
            SendMessageTimeout(popup, MN_GETHMENU, IntPtr.Zero, IntPtr.Zero, 2, 2000, out menu);
            List<Dictionary<string, object>> items = Items(menu);
            IntPtr ignored;
            SendMessageTimeout(icon, WM_CANCELMODE, IntPtr.Zero, IntPtr.Zero, 2, 2000, out ignored);
            // One that was just closing is empty.
            if (items.Count == 0) continue;
            return items;
        }
        throw new Exception("the menu did not open");
    }

    static IntPtr IconOf(int pid) {
        IntPtr icon = WindowsOf(pid).FirstOrDefault(window => ClassOf(window) == "tray_icon_app");
        if (icon == IntPtr.Zero) throw new Exception("there is no icon");
        return icon;
    }

    static object Choose(int pid, IEnumerable<object> path) {
        IntPtr icon = IconOf(pid);
        List<Dictionary<string, object>> items = Menu(pid, icon);
        Dictionary<string, object> chosen = null;
        foreach (string label in path) {
            chosen = items.FirstOrDefault(item => (string)item["label"] == label);
            if (chosen == null) throw new Exception("not in the menu: " + label);
            if (!(bool)chosen["isEnabled"]) throw new Exception("greyed out: " + label);
            items = (List<Dictionary<string, object>>)chosen["items"];
        }
        PostMessage(icon, WM_COMMAND, (IntPtr)(long)(uint)chosen["command"], IntPtr.Zero);
        return true;
    }

    static object Back(IntPtr window) {
        ShowWindowAsync(window, SW_RESTORE);
        return SetForegroundWindow(window);
    }

    static object Alt() {
        keybd_event(0x12, 0, 0, UIntPtr.Zero);
        keybd_event(0x12, 0, 2, UIntPtr.Zero);
        // Until the window in use has it.
        Thread.Sleep(1000);
        return true;
    }

    static object Do(Dictionary<string, object> question) {
        int pid = question.ContainsKey("pid") ? Convert.ToInt32(question["pid"]) : 0;
        switch ((string)question["do"]) {
            case "processes": return Processes();
            case "windows": return Windows(pid);
            case "close": return PostMessage((IntPtr)Convert.ToInt64(question["window"]), WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
            case "leave": return ShowWindowAsync((IntPtr)Convert.ToInt64(question["window"]), SW_MINIMIZE);
            case "back": return Back((IntPtr)Convert.ToInt64(question["window"]));
            case "alt": return Alt();
            case "menu": return Menu(pid, IconOf(pid));
            case "choose": return Choose(pid, ((System.Collections.IEnumerable)question["path"]).Cast<object>());
            default: throw new Exception("unknown: " + question["do"]);
        }
    }

    public static void Run(string named) {
        prefix = named;
        // One for each case: another's goes when that case ends. On a desktop with a taskbar of its own the menu cases fail, since
        // Windows hides a new program's icon behind the ^ arrow.
        if (Process.GetProcessesByName("explorer").Length == 0) new Thread(BeTaskbar) { IsBackground = true }.Start();
        new Thread(UseMouse) { IsBackground = true }.Start();
        JavaScriptSerializer json = new JavaScriptSerializer();
        System.IO.StreamReader questions = new System.IO.StreamReader(Console.OpenStandardInput(), new UTF8Encoding(false));
        System.IO.StreamWriter answers = new System.IO.StreamWriter(Console.OpenStandardOutput(), new UTF8Encoding(false));
        answers.AutoFlush = true;
        answers.WriteLine("ready");
        for (string line = questions.ReadLine(); line != null; line = questions.ReadLine()) {
            Dictionary<string, object> question = json.Deserialize<Dictionary<string, object>>(line);
            Dictionary<string, object> answer = new Dictionary<string, object>();
            answer["id"] = question["id"];
            try {
                answer["value"] = Do(question);
            } catch (Exception error) {
                answer["error"] = error.Message;
            }
            answers.WriteLine(json.Serialize(answer));
        }
    }
}
'@

[Hands]::Run($Prefix)
