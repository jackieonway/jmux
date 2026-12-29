using Microsoft.Win32;
using System;
using System.Diagnostics;
using System.IO;
using System.Text.RegularExpressions;
using System.Windows.Forms;

// 只启动当前用户在本目录登记的 Inno 卸载器，立即退出以便卸载器移除此入口。
internal static class Uninstall
{
    private static int Main(string[] arguments)
    {
        if (arguments.Length == 2 && arguments[0] == "--resolve-lock")
        {
            try { return UninstallLock.Resolve(arguments[1]); }
            catch (Exception) { return 1; }
        }
        const string key = @"HKEY_CURRENT_USER\Software\Microsoft\Windows\CurrentVersion\Uninstall\JMux.Windows.x64_is1";
        try
        {
            const string args = " /SILENT /NORESTART /JMUXUI=1";
            string command = Registry.GetValue(key, "UninstallString", "") as string;
            if (command == null || !command.EndsWith(args, StringComparison.OrdinalIgnoreCase))
                throw new InvalidDataException();
            string path = command.Substring(0, command.Length - args.Length).Trim('"');
            string dir = AppDomain.CurrentDomain.BaseDirectory.TrimEnd('\\');
            if (string.Equals(Path.GetDirectoryName(path), dir, StringComparison.OrdinalIgnoreCase)
                && Regex.IsMatch(Path.GetFileName(path), @"^unins[0-9]{3}\.exe$", RegexOptions.IgnoreCase)
                && File.Exists(Path.ChangeExtension(path, "dat")))
            {
                Process.Start(new ProcessStartInfo(path, args.Trim()) { UseShellExecute = false, WorkingDirectory = dir });
                return 0;
            }
        }
        catch (Exception) { }
        MessageBox.Show("无法启动本目录的卸载程序。请在 Windows「已安装的应用」中卸载 JMux，或原地重装后重试。",
            "JMux", MessageBoxButtons.OK, MessageBoxIcon.Error);
        return 1;
    }
}
