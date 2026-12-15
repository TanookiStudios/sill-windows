# A window for tests/end_to_end.rs's Pencil test: it writes down what Windows tells a program about
# the pen over it (WM_POINTER messages and GetPointerPenInfo, what drawing apps read).
param([string]$Dir)
Add-Type -AssemblyName System.Windows.Forms,System.Drawing
Add-Type -ReferencedAssemblies System.Windows.Forms,System.Drawing -TypeDefinition @'
using System; using System.IO; using System.Runtime.InteropServices; using System.Windows.Forms;
public class PenForm : Form {
  [StructLayout(LayoutKind.Sequential)] public struct PT { public int x, y; }
  [StructLayout(LayoutKind.Sequential)] public struct PI { public int type; public uint id, frame, flags; public IntPtr dev, hwnd; public PT px, hm, pxRaw, hmRaw; public uint time, history; public int input; public uint keys; public ulong perf; public int button; }
  [StructLayout(LayoutKind.Sequential)] public struct PEN { public PI i; public uint penFlags, penMask, pressure, rotation; public int tiltX, tiltY; }
  [DllImport("user32.dll", SetLastError = true)] static extern bool GetPointerPenInfo(uint id, out PEN p);
  public string Log;
  protected override void WndProc(ref Message m) {
    string what = m.Msg == 0x245 ? "update" : m.Msg == 0x246 ? "down" : m.Msg == 0x247 ? "up" : null;
    PEN p;
    if (what != null && GetPointerPenInfo((uint)(m.WParam.ToInt64() & 0xFFFF), out p))
      File.AppendAllText(Log, string.Format("{0} contact={1} canceled={2} pressure={3} tilt={4},{5} at={6},{7}\n", what, (p.i.flags & 4) != 0, (p.i.flags & 0x8000) != 0, p.pressure, p.tiltX, p.tiltY, p.i.px.x, p.i.px.y));
    base.WndProc(ref m);
  }
}
'@
$f = New-Object PenForm
$f.Log = Join-Path $Dir 'events.txt'
$f.Text = 'Sill pen probe'; $f.StartPosition = 'Manual'; $f.Location = '60,60'; $f.Size = '620,420'; $f.TopMost = $true
$f.Add_Shown({
  $f.Activate()
  $c = $f.PointToScreen((New-Object System.Drawing.Point(200, 180)))
  $s = [System.Windows.Forms.Screen]::PrimaryScreen.Bounds
  [IO.File]::WriteAllText((Join-Path $Dir 'where.json'), (@{ screenW = $s.Width; screenH = $s.Height; x = $c.X; y = $c.Y } | ConvertTo-Json))
})
[System.Windows.Forms.Application]::Run($f)
