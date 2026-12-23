# The eyes and fingers of the phone lab on Windows (scripts/phone/lab.mjs): it looks at and types into whichever desktop has the
# input, which is the private one while the pairing screen is up. It runs as the same person as Coy, whose private desktop lets in
# nobody else; no part of Coy knows of it.
# A line on the standard input for each thing to do, a line on the standard output for each answer:
#   desktop          the name of the desktop that has the input
#   picture <file>   writes what the monitors show as a PNG
#   press <key>      Return, Tab or Escape
$ErrorActionPreference = 'Stop'
Add-Type -AssemblyName System.Drawing, System.Windows.Forms
Add-Type -ReferencedAssemblies System.Drawing, System.Drawing.Common, System.Drawing.Primitives, System.Windows.Forms, System.Threading.Thread -TypeDefinition @'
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
        var thread = new Thread(() =>
        {
            IntPtr desktop = OpenInputDesktop(0, false, ReadWriteAndSwitch);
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
      'press' { [void][InputDesktop]::Press($keys[$with]); 'done' }
      default { throw "nobody knows how to $what" }
    }
    [Console]::Out.WriteLine("ok $answer")
  } catch {
    [Console]::Out.WriteLine("no $($_.Exception.Message -replace '\s+', ' ')")
  }
}
