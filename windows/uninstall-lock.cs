using System;
using System.Diagnostics;
using System.IO;
using System.Management;
using System.Runtime.InteropServices;
using System.Security.Principal;
using System.Text;
using System.Text.RegularExpressions;
using System.Windows.Forms;

// 只在交互卸载遇到占用时运行。持有进程句柄直到用户作出选择，禁止按名称结束进程。
internal static class UninstallLock
{
    [DllImport("kernel32.dll", CharSet = CharSet.Unicode, ExactSpelling = true)]
    private static extern int GetPackagePathByFullName(string fullName, ref uint size, StringBuilder path);
    [DllImport("user32.dll")]
    private static extern bool EnumWindows(WindowCallback callback, IntPtr data);
    private delegate bool WindowCallback(IntPtr hwnd, IntPtr data);
    [DllImport("user32.dll")]
    private static extern uint GetWindowThreadProcessId(IntPtr hwnd, out uint pid);
    [DllImport("user32.dll", CharSet = CharSet.Unicode)]
    private static extern int GetClassName(IntPtr hwnd, StringBuilder name, int size);
    [DllImport("user32.dll")]
    private static extern bool PostMessage(IntPtr hwnd, uint msg, IntPtr command, IntPtr data);

    private static bool SameUser(ManagementObject row)
    {
        using (var result = row.InvokeMethod("GetOwnerSid", null, null))
        using (var user = WindowsIdentity.GetCurrent())
            return user.User.Value == (string)result["Sid"];
    }

    private static IntPtr TrayWindow(int id)
    {
        IntPtr found = IntPtr.Zero;
        EnumWindows(delegate(IntPtr hwnd, IntPtr data) {
            uint owner;
            GetWindowThreadProcessId(hwnd, out owner);
            if (owner != id) return true;
            var name = new StringBuilder(128);
            GetClassName(hwnd, name, name.Capacity);
            if (!Regex.IsMatch(name.ToString(), @"^JMux\.Desktop\.[a-f0-9]{64}$")) return true;
            found = hwnd;
            return false;
        }, IntPtr.Zero);
        return found;
    }

    private static bool OfficialDesktop(Process parent, Process child)
    {
        if (parent.SessionId != child.SessionId || parent.StartTime > child.StartTime ||
            !parent.ProcessName.Equals("ChatGPT", StringComparison.OrdinalIgnoreCase)) return false;
        // 直接从 MSIX 目录启动时进程可能没有包身份。用系统注册路径核对实际程序。
        string exe = parent.MainModule.FileName;
        string package = Directory.GetParent(Path.GetDirectoryName(exe)).Name;
        uint size = 32768;
        var location = new StringBuilder((int)size);
        if (!package.StartsWith("OpenAI.Codex_", StringComparison.OrdinalIgnoreCase) ||
            !package.EndsWith("_2p2nqsd0c76g0", StringComparison.OrdinalIgnoreCase) ||
            GetPackagePathByFullName(package, ref size, location) != 0 ||
            !string.Equals(exe, Path.Combine(location.ToString(), @"app\ChatGPT.exe"), StringComparison.OrdinalIgnoreCase))
            return false;
        using (var row = new ManagementObject("Win32_Process.Handle='" + parent.Id + "'"))
            return SameUser(row);
    }

    // Electron 也可能从没有窗口的辅助进程启动转发程序，向上只核对一层同包主程序。
    private static int AskDesktop(Process child, Process parent)
    {
        if (parent.MainWindowHandle == IntPtr.Zero)
        {
            using (var row = new ManagementObject("Win32_Process.Handle='" + parent.Id + "'"))
            {
                int id = Convert.ToInt32(row["ParentProcessId"]);
                if (Regex.IsMatch((string)row["CommandLine"] ?? "", @"(^|\s)--type=utility(\s|$)"))
                    using (var main = Process.GetProcessById(id))
                        if (OfficialDesktop(main, parent) && string.Equals(main.MainModule.FileName,
                            parent.MainModule.FileName, StringComparison.OrdinalIgnoreCase))
                            return Ask(child, main, IntPtr.Zero);
            }
        }
        return Ask(child, parent, IntPtr.Zero);
    }

    private static int Ask(Process child, Process desktop, IntPtr tray)
    {
        string detail = desktop != null
            ? "Codex 桌面端（ChatGPT.exe，PID " + desktop.Id + "）正在通过 JMux（PID " + child.Id + "）共享连接。"
            : "JMux（PID " + child.Id + "）仍在运行。";
        if (tray != IntPtr.Zero || (desktop != null && desktop.MainWindowHandle != IntPtr.Zero))
        {
            detail += desktop != null
                ? "\n\n关闭 Codex 窗口可能中断运行中的任务和手机连接。请先保存工作。"
                : "\n\n退出托盘将断开手机连接，可能影响专用终端。请先保存工作，并在 JMux 中确认退出。";
            var choice = MessageBox.Show(detail + "\n\n是否请求退出并继续卸载？选择“否”可自行退出后重试。",
                "卸载 JMux", MessageBoxButtons.YesNoCancel, MessageBoxIcon.Warning, MessageBoxDefaultButton.Button3);
            if (choice == DialogResult.Cancel) return 2;
            if (child.HasExited) return 0;
            if (choice == DialogResult.Yes)
            {
                if (desktop != null)
                {
                    if (!desktop.HasExited) desktop.CloseMainWindow();
                }
                else if (TrayWindow(child.Id) == tray)
                {
                    // 与 windows_tray.rs 的托盘菜单“退出”一致，保留终端确认流程。
                    PostMessage(tray, 0x0111, new IntPtr(102), IntPtr.Zero);
                }
                if (child.WaitForExit(4000)) return 0;
            }
        }
        string hint = desktop != null ? "请在 Codex 中完成退出，包括系统托盘中的后台程序。" :
            "请通过 JMux 托盘或原控制台正常退出，先保存专用终端中的工作。";
        return MessageBox.Show(detail + "\n\n" + hint,
            "卸载 JMux", MessageBoxButtons.RetryCancel, MessageBoxIcon.Warning) == DialogResult.Retry ? 0 : 2;
    }

    // 0 表示重新检测，2 表示取消，1 交回向导提示文件权限或其他占用。
    internal static int Resolve(string path)
    {
        string dir = AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\');
        if (!string.Equals(Path.GetDirectoryName(path), dir, StringComparison.OrdinalIgnoreCase) ||
            !Regex.IsMatch(Path.GetFileName(path), @"^jmux\.exe(\.previous-[a-f0-9]{64}\.old)?$", RegexOptions.IgnoreCase))
            return 1;
        int session = Process.GetCurrentProcess().SessionId;
        using (var query = new ManagementObjectSearcher("SELECT * FROM Win32_Process WHERE SessionId=" +
            session + " AND (Name='jmux.exe' OR Name LIKE 'jmux.exe.previous-%.old')"))
        using (var rows = query.Get())
        foreach (ManagementObject row in rows)
        {
            // 原地升级重命名正在运行的映像后，Windows 仍可能报告启动时的 jmux.exe 路径。
            string image = (string)row["ExecutablePath"];
            if (!string.Equals(image, path, StringComparison.OrdinalIgnoreCase) &&
                !string.Equals(image, Path.Combine(dir, "jmux.exe"), StringComparison.OrdinalIgnoreCase)) continue;
            using (var child = Process.GetProcessById(Convert.ToInt32(row["ProcessId"])))
            {
                if (child.Handle == IntPtr.Zero || !SameUser(row) ||
                    !string.Equals(child.MainModule.FileName, image, StringComparison.OrdinalIgnoreCase)) continue;
                IntPtr tray = TrayWindow(child.Id);
                if (tray == IntPtr.Zero && Regex.IsMatch((string)row["CommandLine"] ?? "", @"(^|\s)app-server(\s|$)"))
                    using (var parent = Process.GetProcessById(Convert.ToInt32(row["ParentProcessId"])))
                        if (OfficialDesktop(parent, child)) return AskDesktop(child, parent);
                return Ask(child, null, tray);
            }
        }
        return 1;
    }
}
