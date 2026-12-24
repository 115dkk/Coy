# The eyes and fingers of the phone lab on Windows (scripts/phone/lab.mjs): it looks at and types into whichever desktop has the
# input, which is the private one while the pairing screen is up. It runs as the same person as Coy, whose private desktop lets in
# nobody else; no part of Coy knows of it. Windows' own PowerShell (5.1) runs it: there these classes lie in two assemblies, and in the
# newer one in a dozen that change with its version.
# A line on the standard input for each thing to do, a line on the standard output for each answer:
#   desktop          the name of the desktop that has the input
#   picture <file>   writes what the monitors show as a PNG
#   press <key>      Return, Tab or Escape
$ErrorActionPreference = 'Stop'
Add-Type -ReferencedAssemblies System.Drawing -TypeDefinition @'
using System;
using System.ComponentModel;
using System.Drawing;
using System.Drawing.Imaging;
using System.Runtime.InteropServices;
using System.Text;
using System.Threading;

public static class InputDesktop
{
    const uint ReadWriteAndSwitch = 0x01FF;
    [DllImport("user32.dll", SetLastError = true)] static extern IntPtr OpenInputDesktop(uint flags, bool inherit, uint access);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SetThreadDesktop(IntPtr desktop);
    [DllImport("user32.dll", SetLastError = true)] static extern bool CloseDesktop(IntPtr desktop);
    [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern bool GetUserObjectInformationW(IntPtr obj, int index, StringBuilder text, int bytes, out int needed);
    [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)] static extern IntPtr OpenDesktopW(string name, uint flags, bool inherit, uint access);
    [DllImport("user32.dll", SetLastError = true)] static extern bool SwitchDesktop(IntPtr desktop);
    [DllImport("user32.dll")] static extern bool SetProcessDpiAwarenessContext(IntPtr context);
    [DllImport("user32.dll")] static extern int GetSystemMetrics(int index);
    [DllImport("user32.dll")] static extern void keybd_event(byte key, byte scan, uint flags, UIntPtr extra);

    // Per monitor, version 2: the picture has the pixels of the monitors and not those of a scaled copy.
    public static void Sharp() { SetProcessDpiAwarenessContext(new IntPtr(-4)); }

    // A thread belongs to one desktop and can only be moved while it has no window, so each thing is done by a new one.
    static T There<T>(Func<IntPtr, T> act)
    {
        T done = default(T);
        Exception failure = null;
        IntPtr desktop = IntPtr.Zero;
        var thread = new Thread(() =>
        {
            desktop = OpenInputDesktop(0, false, ReadWriteAndSwitch);
            try
            {
                if (desktop == IntPtr.Zero) throw new Win32Exception(Marshal.GetLastWin32Error(), "OpenInputDesktop");
                if (!SetThreadDesktop(desktop)) throw new Win32Exception(Marshal.GetLastWin32Error(), "SetThreadDesktop");
                done = act(desktop);
            }
            catch (Exception error) { failure = error; }
        });
        thread.Start();
        thread.Join();
        // Windows keeps a desktop for as long as anybody holds it, and what becomes of one that nobody holds is what the lab asks.
        // The thread may still be on its way out for a moment after it was joined, and a desktop is not closed under a thread.
        for (int tries = 0; desktop != IntPtr.Zero && !CloseDesktop(desktop); tries += 1)
        {
            if (tries == 100) throw new Win32Exception(Marshal.GetLastWin32Error(), "CloseDesktop");
            Thread.Sleep(20);
        }
        if (failure != null) throw new Exception(failure.Message, failure);
        return done;
    }

    public static string Name()
    {
        return There(desktop =>
        {
            var name = new StringBuilder(256);
            int needed;
            if (!GetUserObjectInformationW(desktop, 2, name, name.Capacity * 2, out needed)) throw new Win32Exception(Marshal.GetLastWin32Error());
            return name.ToString();
        });
    }

    public static bool Picture(string file)
    {
        return There(desktop =>
        {
            // The whole of all monitors: SM_XVIRTUALSCREEN and those after it.
            var all = new Rectangle(GetSystemMetrics(76), GetSystemMetrics(77), GetSystemMetrics(78), GetSystemMetrics(79));
            using (var picture = new Bitmap(all.Width, all.Height, PixelFormat.Format32bppRgb))
            {
                using (var graphics = Graphics.FromImage(picture)) graphics.CopyFromScreen(all.Location, Point.Empty, all.Size);
                picture.Save(file, ImageFormat.Png);
            }
            return true;
        });
    }

    static IntPtr held;
    public static void Hold() { held = OpenInputDesktop(0, false, ReadWriteAndSwitch); }
    public static void Release() { CloseDesktop(held); }

    [DllImport("user32.dll", SetLastError = true, CharSet = CharSet.Unicode)]
    static extern IntPtr CreateDesktopW(string name, IntPtr device, IntPtr mode, uint flags, uint access, IntPtr security);
    // Away and back again.
    public static void Bounce()
    {
        IntPtr other = CreateDesktopW("CoyBounce", IntPtr.Zero, IntPtr.Zero, 0, 0x01FF, IntPtr.Zero);
        SwitchDesktop(other);
        Thread.Sleep(200);
        Home();
        CloseDesktop(other);
    }

    public static void Home()
    {
        IntPtr desktop = OpenDesktopW("Default", 0, false, ReadWriteAndSwitch);
        if (desktop == IntPtr.Zero || !SwitchDesktop(desktop)) throw new Win32Exception(Marshal.GetLastWin32Error(), "SwitchDesktop");
        CloseDesktop(desktop);
    }

    public static bool Press(byte key)
    {
        return There(desktop =>
        {
            keybd_event(key, 0, 0, UIntPtr.Zero);
            Thread.Sleep(40);
            keybd_event(key, 0, 2, UIntPtr.Zero);
            return true;
        });
    }
}
'@
[InputDesktop]::Sharp()
$keys = @{ Return = 0x0D; Tab = 0x09; Escape = 0x1B }
[Console]::Out.WriteLine('ready')
while ($null -ne ($line = [Console]::In.ReadLine())) {
  $what, $with = $line -split ' ', 2
  try {
    $answer = switch ($what) {
      'desktop' { [InputDesktop]::Name() }
      'picture' { [void][InputDesktop]::Picture($with); 'done' }
      'hold' { [InputDesktop]::Hold(); 'done' }
      'release' { [InputDesktop]::Release(); 'done' }
      'bounce' { [InputDesktop]::Bounce(); 'done' }
      'home' { [InputDesktop]::Home(); 'done' }
      'press' { [void][InputDesktop]::Press($keys[$with]); 'done' }
      default { throw "nobody knows how to $what" }
    }
    [Console]::Out.WriteLine("ok $answer")
  } catch {
    [Console]::Out.WriteLine("no $($_.Exception.Message -replace '\s+', ' ')")
  }
}
