# Verify the actual packaged PE resources and, optionally, the real app window.
# The window probe uses a unique disposable profile and never opens a live profile.
param(
    [Parameter(Mandatory)][string]$Binary,
    [switch]$ResourcesOnly
)
$ErrorActionPreference = 'Stop'
if (!$IsWindows) { throw 'Windows and PowerShell 7 required.' }
$binaryPath = (Resolve-Path -LiteralPath $Binary).Path
$iconPath = (Resolve-Path -LiteralPath "$PSScriptRoot/../assets/low-browser.ico").Path
$source = [IO.File]::ReadAllBytes($iconPath)
if (-not ('LowIconProbe' -as [type])) {
Add-Type -TypeDefinition @'
using System;
using System.Runtime.InteropServices;
public static class LowIconProbe {
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    public static extern IntPtr LoadLibraryExW(string file, IntPtr reserved, uint flags);
    [DllImport("kernel32.dll", SetLastError=true)]
    public static extern bool FreeLibrary(IntPtr module);
    [DllImport("kernel32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern IntPtr FindResourceW(IntPtr module, IntPtr name, IntPtr type);
    [DllImport("kernel32.dll", SetLastError=true)]
    private static extern uint SizeofResource(IntPtr module, IntPtr resource);
    [DllImport("kernel32.dll", SetLastError=true)]
    private static extern IntPtr LoadResource(IntPtr module, IntPtr resource);
    [DllImport("kernel32.dll")]
    private static extern IntPtr LockResource(IntPtr data);
    [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern IntPtr LoadImageW(IntPtr module, string file, uint type, int cx, int cy, uint flags);
    [DllImport("user32.dll", SetLastError=true)]
    private static extern bool DestroyIcon(IntPtr icon);
    [DllImport("user32.dll", CharSet=CharSet.Unicode, SetLastError=true)]
    private static extern IntPtr SendMessageTimeoutW(IntPtr hwnd, uint msg, UIntPtr wparam, IntPtr lparam,
        uint flags, uint timeout, out UIntPtr result);
    public static byte[] Resource(IntPtr module, int kind, int id) {
        IntPtr found=FindResourceW(module,(IntPtr)id,(IntPtr)kind);
        if(found==IntPtr.Zero) throw new Exception("Missing PE resource " + kind + "/" + id);
        uint size=SizeofResource(module,found);
        if(size==0 || size>1048576) throw new Exception("Unexpected resource size");
        IntPtr loaded=LoadResource(module,found);
        IntPtr data=LockResource(loaded);
        if(data==IntPtr.Zero) throw new Exception("Unable to read PE resource");
        byte[] bytes=new byte[(int)size]; Marshal.Copy(data,bytes,0,bytes.Length); return bytes;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct ICONINFO {
        [MarshalAs(UnmanagedType.Bool)] public bool fIcon;
        public uint xHotspot, yHotspot;
        public IntPtr hbmMask, hbmColor;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct BITMAP {
        public int bmType, bmWidth, bmHeight, bmWidthBytes;
        public ushort bmPlanes, bmBitsPixel;
        public IntPtr bmBits;
    }
    [StructLayout(LayoutKind.Sequential)]
    private struct BITMAPINFOHEADER {
        public uint biSize;
        public int biWidth, biHeight;
        public ushort biPlanes, biBitCount;
        public uint biCompression, biSizeImage;
        public int biXPelsPerMeter, biYPelsPerMeter;
        public uint biClrUsed, biClrImportant;
    }
    [DllImport("user32.dll", SetLastError=true)]
    private static extern bool GetIconInfo(IntPtr icon, out ICONINFO info);
    [DllImport("user32.dll")]
    private static extern IntPtr GetDC(IntPtr hwnd);
    [DllImport("user32.dll")]
    private static extern int ReleaseDC(IntPtr hwnd, IntPtr dc);
    [DllImport("gdi32.dll")]
    private static extern bool DeleteObject(IntPtr bitmap);
    [DllImport("gdi32.dll", CharSet=CharSet.Unicode)]
    private static extern int GetObjectW(IntPtr bitmap, int size, out BITMAP result);
    [DllImport("gdi32.dll")]
    private static extern int GetDIBits(IntPtr dc, IntPtr bitmap, uint start, uint lines,
        [Out] byte[] pixels, ref BITMAPINFOHEADER info, uint usage);
    private static byte[] IconPixels(IntPtr icon, int size) {
        ICONINFO ii;
        if(!GetIconInfo(icon,out ii)) throw new Exception("GetIconInfo failed");
        IntPtr dc=IntPtr.Zero;
        try {
            if(!ii.fIcon || ii.hbmColor==IntPtr.Zero) throw new Exception("Expected a color icon");
            dc=GetDC(IntPtr.Zero);
            if(dc==IntPtr.Zero) throw new Exception("GetDC failed");
            BITMAP bitmap;
            if(GetObjectW(ii.hbmColor,Marshal.SizeOf(typeof(BITMAP)),out bitmap)==0 || bitmap.bmWidth!=size || Math.Abs(bitmap.bmHeight)!=size)
                throw new Exception("Native icon dimensions mismatch");
            var info=new BITMAPINFOHEADER { biSize=40, biWidth=size, biHeight=-size, biPlanes=1, biBitCount=32 };
            byte[] pixels=new byte[size*size*4];
            if(GetDIBits(dc,ii.hbmColor,0,(uint)size,pixels,ref info,0)!=size) throw new Exception("GetDIBits failed");
            return pixels;
        } finally {
            if(dc!=IntPtr.Zero) ReleaseDC(IntPtr.Zero,dc);
            if(ii.hbmColor!=IntPtr.Zero) DeleteObject(ii.hbmColor);
            if(ii.hbmMask!=IntPtr.Zero) DeleteObject(ii.hbmMask);
        }
    }
    public static bool WindowIconMatches(IntPtr hwnd, string file, uint type, int size) {
        UIntPtr result;
        // WM_GETICON, SMTO_ABORTIFHUNG, 2 seconds. Never block indefinitely.
        if(SendMessageTimeoutW(hwnd,0x7f,(UIntPtr)type,IntPtr.Zero,2,2000,out result)==IntPtr.Zero || result==UIntPtr.Zero)
            return false;
        IntPtr expected=LoadImageW(IntPtr.Zero,file,1,size,size,0x10); // IMAGE_ICON, LR_LOADFROMFILE
        if(expected==IntPtr.Zero) throw new Exception("Unable to load source ICO with Windows");
        try {
            byte[] actual=IconPixels((IntPtr)unchecked((long)result.ToUInt64()),size);
            byte[] reference=IconPixels(expected,size);
            for(int i=0;i<actual.Length;i+=4) {
                if(actual[i]!=reference[i] || actual[i+1]!=reference[i+1] || actual[i+2]!=reference[i+2] || actual[i+3]!=reference[i+3]) return false;
            }
            return true;
        } finally { DestroyIcon(expected); }
    }
}
'@
}
# LOAD_LIBRARY_AS_DATAFILE | LOAD_LIBRARY_AS_IMAGE_RESOURCE: do not execute the binary.
$module = [LowIconProbe]::LoadLibraryExW($binaryPath, [IntPtr]::Zero, 0x22)
if ($module -eq [IntPtr]::Zero) { throw 'Cannot map executable resources.' }
try {
    $group = [LowIconProbe]::Resource($module, 14, 1) # RT_GROUP_ICON ordinal 1
    if ($source.Length -lt 134 -or [BitConverter]::ToUInt16($source, 0) -ne 0 -or [BitConverter]::ToUInt16($source, 2) -ne 1 -or [BitConverter]::ToUInt16($source, 4) -ne 8 -or
        $group.Length -ne (6 + 8*14) -or [BitConverter]::ToUInt16($group, 0) -ne 0 -or [BitConverter]::ToUInt16($group, 2) -ne 1 -or [BitConverter]::ToUInt16($group, 4) -ne 8) { throw 'Unexpected ICO/resource group directory.' }
    $sizes = @(16,24,32,48,64,96,128,256)
    for ($i=0; $i -lt 8; $i++) {
        $src = 6+16*$i; $entry = 6+14*$i
        $width = if ($sizes[$i] -eq 256) { 0 } else { $sizes[$i] }
        if ($source[$src] -ne $width -or $source[$src+1] -ne $width -or $group[$entry] -ne $width -or $group[$entry+1] -ne $width) { throw 'Icon dimensions differ.' }
        $size = [BitConverter]::ToUInt32($source, $src+8)
        $offset = [BitConverter]::ToUInt32($source, $src+12)
        $id = [BitConverter]::ToUInt16($group, $entry+12)
        if ($size -eq 0 -or $offset+$size -gt $source.Length -or [BitConverter]::ToUInt32($group, $entry+8) -ne $size) { throw 'Invalid icon resource size.' }
        $actual = [LowIconProbe]::Resource($module, 3, $id) # RT_ICON
        if ($actual.Length -ne $size -or [Convert]::ToBase64String($actual) -ne [Convert]::ToBase64String($source, $offset, $size)) { throw "PE icon frame $($sizes[$i]) differs from approved ICO." }
    }
} finally { [void][LowIconProbe]::FreeLibrary($module) }
Write-Output 'Verified all 8 embedded icon frames byte-for-byte.'
if ($ResourcesOnly) { return }

$tmp = Join-Path ([IO.Path]::GetTempPath()) ("low-icon-" + [Guid]::NewGuid().ToString('N'))
New-Item -ItemType Directory -Path $tmp | Out-Null
$process = $null
$old = $env:LOW_BROWSER_DATA
try {
    $env:LOW_BROWSER_DATA = $tmp
    $process = Start-Process -FilePath $binaryPath -ArgumentList '--temporary-profile' -PassThru
    $deadline = [DateTime]::UtcNow.AddSeconds(35)
    $verified = $false
    while ([DateTime]::UtcNow -lt $deadline) {
        $process.Refresh()
        if ($process.HasExited) { throw 'Browser exited before icon verification.' }
        $hwnd = $process.MainWindowHandle
        if ($hwnd -ne [IntPtr]::Zero -and $process.MainWindowTitle.StartsWith('LOW-BROWSER')) {
            if ([LowIconProbe]::WindowIconMatches($hwnd,$iconPath,1,256) -and [LowIconProbe]::WindowIconMatches($hwnd,$iconPath,0,32)) {
                $verified = $true; break
            }
        }
        Start-Sleep -Milliseconds 250
    }
    if (!$verified) { throw 'Actual browser window ICON_BIG/ICON_SMALL mismatch or timeout.' }
    Write-Output 'Verified actual LOW Browser window and taskbar icons against the source ICO.'
    if (!$process.CloseMainWindow() -or !$process.WaitForExit(25000)) { throw 'Disposable window failed to close normally.' }
    if ($process.ExitCode -ne 0) { throw "Unexpected browser exit: $($process.ExitCode)." }
} finally {
    $env:LOW_BROWSER_DATA = $old
    if ($process -and !$process.HasExited) { $process.Kill(); $process.WaitForExit() }
    Remove-Item -LiteralPath $tmp -Recurse -Force -ErrorAction SilentlyContinue
}
