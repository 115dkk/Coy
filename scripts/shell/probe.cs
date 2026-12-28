using System;
using System.ComponentModel;
using System.Diagnostics;
using System.IO;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

// Windows PowerShell compiles this with the .NET Framework compiler on windows-2022.
public static class Probe {
    [StructLayout(LayoutKind.Sequential)]
    struct Startup {
        public int size;
        public IntPtr reserved, desktop, title;
        public int x, y, width, height, columns, rows, fill, flags;
        public short show, bytes;
        public IntPtr data, stdin, stdout, stderr;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Child {
        public IntPtr process, thread;
        public int pid, tid;
    }
    [StructLayout(LayoutKind.Sequential)]
    struct Limits {
        public long userTime, jobTime;
        public int flags;
        public UIntPtr min, max;
        public int processes;
        public UIntPtr affinity;
        public int priority, scheduling;
        public ulong reads, writes, other, readBytes, writtenBytes, otherBytes;
        public UIntPtr processMemory, jobMemory, peakProcess, peakJob;
    }

    const string Kernel = "kernel32.dll";
    [DllImport(Kernel, SetLastError=true)] static extern bool FreeConsole();
    [DllImport(Kernel, SetLastError=true)] static extern bool AllocConsole();
    [DllImport(Kernel, SetLastError=true)] static extern bool GenerateConsoleCtrlEvent(int signal, int group);
    [DllImport(Kernel, SetLastError=true)] static extern IntPtr CreateJobObjectW(IntPtr security, IntPtr name);
    [DllImport(Kernel, SetLastError=true)] static extern bool SetInformationJobObject(IntPtr job, int kind, ref Limits limits, int size);
    [DllImport(Kernel, SetLastError=true)] static extern bool AssignProcessToJobObject(IntPtr job, IntPtr process);
    [DllImport(Kernel, SetLastError=true, CharSet=CharSet.Unicode)]
    static extern bool CreateProcess(string exe, StringBuilder command, IntPtr processSecurity, IntPtr threadSecurity,
        bool inherit, int flags, IntPtr env, string cwd, ref Startup startup, out Child child);
    [DllImport(Kernel, SetLastError=true)] static extern uint ResumeThread(IntPtr thread);
    [DllImport(Kernel, SetLastError=true)] static extern bool TerminateProcess(IntPtr process, int status);
    [DllImport(Kernel, SetLastError=true)] static extern bool GetExitCodeProcess(IntPtr process, out int status);
    [DllImport(Kernel, SetLastError=true)] static extern bool CloseHandle(IntPtr handle);

    static void Check(bool ok) {
        if (!ok) throw new Win32Exception(Marshal.GetLastWin32Error());
    }

    // A headless runner need not have a console. Never change its code page or signal its group.
    static void ConsoleOfOurOwn() {
        FreeConsole();
        Check(AllocConsole());
    }

    public static void Bytes(string shell) {
        ConsoleOfOurOwn();
        var start = new ProcessStartInfo(shell, "probe.sh") { UseShellExecute = false, RedirectStandardOutput = true };
        using (var child = Process.Start(start))
        using (var bytes = new MemoryStream()) {
            child.StandardOutput.BaseStream.CopyTo(bytes);
            child.WaitForExit();
            File.WriteAllText("result", "exit=" + child.ExitCode + " hex=" + BitConverter.ToString(bytes.ToArray()));
        }
    }

    public static void End(string shell, string mode) {
        ConsoleOfOurOwn();
        var startup = new Startup { size = Marshal.SizeOf(typeof(Startup)) };
        var command = new StringBuilder("\"" + shell + "\" probe.sh");
        var job = CreateJobObjectW(IntPtr.Zero, IntPtr.Zero);
        Check(job != IntPtr.Zero);
        Child child = new Child();
        Process root = null, sleeper = null;
        try {
            // As in mixdog-spawn: assign before the first instruction so even the first child belongs to the job.
            const int ExtendedLimitInformation = 9, KillOnJobClose = 0x2000;
            var limits = new Limits { flags = KillOnJobClose };
            Check(SetInformationJobObject(job, ExtendedLimitInformation, ref limits, Marshal.SizeOf(limits)));
            const int Suspended = 4, NewProcessGroup = 0x200;
            Check(CreateProcess(shell, command, IntPtr.Zero, IntPtr.Zero, false, Suspended | NewProcessGroup,
                IntPtr.Zero, null, ref startup, out child));
            Check(AssignProcessToJobObject(job, child.process));
            root = Process.GetProcessById(child.pid);
            Check(ResumeThread(child.thread) != uint.MaxValue);
            var timer = Stopwatch.StartNew();
            while (!File.Exists("ready")) {
                if (root.HasExited || timer.ElapsedMilliseconds > 8000) throw new Exception("No sleeping grandchild");
                Thread.Sleep(20);
            }
            sleeper = Process.GetProcessById(int.Parse(File.ReadAllText("ready")));
            if (sleeper.HasExited || root.HasExited) throw new Exception("Exited before probe");
            if (mode == "job") {
                Check(CloseHandle(job));
                job = IntPtr.Zero;
            } else if (mode == "break") {
                const int CtrlBreak = 1;
                Check(GenerateConsoleCtrlEvent(CtrlBreak, child.pid));
            } else {
                Check(TerminateProcess(child.process, 99));
            }
            // GetProcessById did not start the process. Its ExitCode can be unavailable after it exits.
            string status = "still running";
            if (root.WaitForExit(4000)) {
                int code;
                Check(GetExitCodeProcess(child.process, out code));
                status = code.ToString();
            }
            string alive = sleeper.WaitForExit(1000) ? "exited" : "alive";
            string traps = File.Exists("traps") ? String.Join(",", File.ReadAllLines("traps")) : "none";
            File.WriteAllText("result", "exit=" + status + " grandchild=" + alive + " traps=" + traps);
        } finally {
            // In the shell-only and Break runs the job stays open until after observing the sleeper.
            if (job != IntPtr.Zero) CloseHandle(job);
            if (child.process != IntPtr.Zero) {
                if (root == null) TerminateProcess(child.process, 99);
                CloseHandle(child.thread);
                CloseHandle(child.process);
            }
            if (sleeper != null) { sleeper.WaitForExit(2000); sleeper.Dispose(); }
            if (root != null) { root.WaitForExit(2000); root.Dispose(); }
        }
    }
}
