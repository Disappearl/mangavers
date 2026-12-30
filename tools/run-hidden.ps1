# Runs a command on a separate, never-shown Windows desktop, so windows it opens stay invisible.
# Usage: powershell -File tools/run-hidden.ps1 -Command "cmd /c ..." -WorkDir <dir> [-TimeoutSec 600]
param(
    [Parameter(Mandatory = $true)][string]$Command,
    [Parameter(Mandatory = $true)][string]$WorkDir,
    [int]$TimeoutSec = 600
)

Add-Type -TypeDefinition @'
using System;
using System.Diagnostics;
using System.Runtime.InteropServices;

public static class HiddenDesktop {
    [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr CreateDesktop(string name, IntPtr device, IntPtr devmode, int flags, uint access, IntPtr sa);
    [DllImport("user32.dll")] static extern bool CloseDesktop(IntPtr desktop);

    [StructLayout(LayoutKind.Sequential, CharSet = CharSet.Unicode)]
    struct STARTUPINFO {
        public int cb; public string lpReserved; public string lpDesktop; public string lpTitle;
        public int dwX, dwY, dwXSize, dwYSize, dwXCountChars, dwYCountChars, dwFillAttribute, dwFlags;
        public short wShowWindow, cbReserved2; public IntPtr lpReserved2, hStdInput, hStdOutput, hStdError;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct PROCESS_INFORMATION { public IntPtr hProcess, hThread; public int dwProcessId, dwThreadId; }

    [DllImport("kernel32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool CreateProcess(string app, string cmd, IntPtr pa, IntPtr ta, bool inherit, uint flags,
        IntPtr env, string cwd, ref STARTUPINFO si, out PROCESS_INFORMATION pi);
    [DllImport("kernel32.dll")] static extern uint WaitForSingleObject(IntPtr handle, uint ms);
    [DllImport("kernel32.dll")] static extern bool GetExitCodeProcess(IntPtr handle, out uint code);
    [DllImport("kernel32.dll")] static extern bool CloseHandle(IntPtr handle);

    public static int Run(string command, string cwd, int timeoutMs) {
        const string name = "chistovik_check";
        IntPtr desktop = CreateDesktop(name, IntPtr.Zero, IntPtr.Zero, 0, 0x10000000u, IntPtr.Zero);
        if (desktop == IntPtr.Zero) return -1000 - Marshal.GetLastWin32Error();
        var si = new STARTUPINFO();
        si.cb = Marshal.SizeOf(typeof(STARTUPINFO));
        si.lpDesktop = name;
        PROCESS_INFORMATION pi;
        if (!CreateProcess(null, command, IntPtr.Zero, IntPtr.Zero, false, 0x08000000u, IntPtr.Zero, cwd, ref si, out pi)) {
            int err = Marshal.GetLastWin32Error();
            CloseDesktop(desktop);
            return -2000 - err;
        }
        uint wait = WaitForSingleObject(pi.hProcess, (uint)timeoutMs);
        if (wait != 0) {
            // timed out: take the whole tree down (the window, the engine, WebView2)
            Process.Start(new ProcessStartInfo("taskkill", "/T /F /PID " + pi.dwProcessId) { CreateNoWindow = true, UseShellExecute = false }).WaitForExit();
        }
        uint code;
        GetExitCodeProcess(pi.hProcess, out code);
        CloseHandle(pi.hProcess); CloseHandle(pi.hThread);
        CloseDesktop(desktop);
        return wait != 0 ? -1 : (int)code;
    }
}
'@

$code = [HiddenDesktop]::Run($Command, $WorkDir, $TimeoutSec * 1000)
Write-Output "exit code: $code"
