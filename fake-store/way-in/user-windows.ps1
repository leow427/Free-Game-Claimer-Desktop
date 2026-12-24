# The test user's eyes and hands on Windows, for all test copies at once: windows.mjs starts it and asks, one line of JSON
# each way. It sees only windows and menus of processes named like a test copy.

param([Parameter(Mandatory)][string]$Prefix, [Parameter(Mandatory)][string]$Browser)

$ErrorActionPreference = "Stop"

# WebView2 ignores its variables then, and FGCD would look for the real stores.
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
using Microsoft.Win32;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;
using System.Web.Script.Serialization;

public static class Hands {
    delegate bool OnWindow(IntPtr window, IntPtr data);
    [StructLayout(LayoutKind.Sequential)] struct Point { public int X, Y; }
    [StructLayout(LayoutKind.Sequential)] struct Place { public int Left, Top, Right, Bottom; }
    [StructLayout(LayoutKind.Sequential)] struct Icon { public int Size; public IntPtr Window; public uint Id; public Guid Guid; }
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern uint RegisterWindowMessage(string name);
    [DllImport("shell32")] static extern int Shell_NotifyIconGetRect(ref Icon icon, out Place place);
    [DllImport("user32")] static extern bool EnumWindows(OnWindow found, IntPtr data);
    [DllImport("user32")] static extern uint GetWindowThreadProcessId(IntPtr window, out uint pid);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetClassName(IntPtr window, StringBuilder name, int size);
    [DllImport("user32", CharSet = CharSet.Unicode)] static extern int GetWindowText(IntPtr window, StringBuilder text, int size);
    [DllImport("user32")] static extern bool IsWindowVisible(IntPtr window);
    [DllImport("user32")] static extern bool IsIconic(IntPtr window);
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

    const uint BY_POSITION = 0x400, GREYED = 0x1 | 0x2, CHECKED = 0x8, SEPARATOR = 0x800;
    const uint WM_CLOSE = 0x10, WM_CANCELMODE = 0x1F, WM_COMMAND = 0x111, WM_RBUTTONUP = 0x205, MN_GETHMENU = 0x1E1;
    /// From the tray-icon crate: what the taskbar sends it for its icon.
    const uint WM_USER_TRAYICON = 6002;

    static string prefix;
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
        foreach (Process process in Process.GetProcesses()) {
            using (process) {
                if (!process.ProcessName.StartsWith(prefix)) continue;
                if (!commands.ContainsKey(process.Id)) {
                    string query = "SELECT CommandLine FROM Win32_Process WHERE ProcessId = " + process.Id;
                    using (ManagementObjectSearcher search = new ManagementObjectSearcher(query))
                        foreach (ManagementBaseObject one in search.Get()) commands[process.Id] = one["CommandLine"] as string;
                }
                string command;
                // It may have ended meanwhile.
                if (!commands.TryGetValue(process.Id, out command) || command == null) continue;
                all.Add(new { pid = process.Id, name = process.ProcessName, command });
            }
        }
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

    /// Whether the icon is in the taskbar. Its number there is the first or second its program gave out.
    static int PlaceOf(IntPtr window) {
        int result = 0;
        for (uint id = 0; id < 4; id++) {
            Icon icon = new Icon { Size = Marshal.SizeOf(typeof(Icon)), Window = window, Id = id };
            Place place;
            result = Shell_NotifyIconGetRect(ref icon, out place);
            if (result == 0) return 0;
        }
        return result;
    }

    /// Windows hides new icons behind the ^ arrow, where a menu opens only while the arrow is. This is a user who drags it out.
    static void TakeOut(int pid, IntPtr icon) {
        string name = Process.GetProcessById(pid).ProcessName;
        int result = 0, known = 0;
        bool isOut = false;
        for (int tries = 0; tries < 80; tries++) {
            result = PlaceOf(icon);
            if (result == 0) return;
            Thread.Sleep(50);
            if (isOut) continue;
            using (RegistryKey all = Registry.CurrentUser.OpenSubKey(@"Control Panel\NotifyIconSettings")) {
                string[] names = all == null ? new string[0] : all.GetSubKeyNames();
                known = names.Length;
                foreach (string one in names) {
                    using (RegistryKey own = all.OpenSubKey(one, true)) {
                        if (!((string)own.GetValue("ExecutablePath", "")).EndsWith("\\" + name + ".exe")) continue;
                        own.SetValue("IsPromoted", 1);
                        isOut = true;
                    }
                }
            }
            // The taskbar looks at that when an icon comes, and this is what it says to all programs when it starts anew itself.
            if (isOut) PostMessage(icon, RegisterWindowMessage("TaskbarCreated"), IntPtr.Zero, IntPtr.Zero);
        }
        throw new Exception("the icon is not in the taskbar: 0x" + result.ToString("x") + ", " + (isOut ? "taken out" : "not among " + known));
    }

    /// Opens the menu as a right-click on the icon does, reads it and closes it again.
    static List<Dictionary<string, object>> Menu(int pid, IntPtr icon) {
        TakeOut(pid, icon);
        PostMessage(icon, WM_USER_TRAYICON, IntPtr.Zero, (IntPtr)WM_RBUTTONUP);
        for (int tries = 0; tries < 60; tries++) {
            Thread.Sleep(50);
            IntPtr popup = WindowsOf(pid).FirstOrDefault(window => IsWindowVisible(window) && ClassOf(window) == "#32768");
            if (popup == IntPtr.Zero) continue;
            IntPtr menu;
            SendMessageTimeout(popup, MN_GETHMENU, IntPtr.Zero, IntPtr.Zero, 2, 2000, out menu);
            List<Dictionary<string, object>> items = Items(menu);
            IntPtr ignored;
            SendMessageTimeout(icon, WM_CANCELMODE, IntPtr.Zero, IntPtr.Zero, 2, 2000, out ignored);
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

    static object Do(Dictionary<string, object> question) {
        int pid = question.ContainsKey("pid") ? Convert.ToInt32(question["pid"]) : 0;
        switch ((string)question["do"]) {
            case "processes": return Processes();
            case "windows": return Windows(pid);
            case "close": return PostMessage((IntPtr)Convert.ToInt64(question["window"]), WM_CLOSE, IntPtr.Zero, IntPtr.Zero);
            case "menu": return Menu(pid, IconOf(pid));
            case "choose": return Choose(pid, ((System.Collections.IEnumerable)question["path"]).Cast<object>());
            default: throw new Exception("unknown: " + question["do"]);
        }
    }

    public static void Run(string named) {
        prefix = named;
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
