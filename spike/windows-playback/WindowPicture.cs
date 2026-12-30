using System.Runtime.InteropServices;
using System.Runtime.InteropServices.WindowsRuntime;
using Windows.Graphics.Imaging;
using Windows.Storage.Streams;

namespace Playback;

/// <summary>A PNG of a window as the desktop composes it, the video included.</summary>
static class WindowPicture
{
    public static async Task SaveAsync(nint window, string path)
    {
        var (width, height, pixels) = Capture(window);
        using var stream = new InMemoryRandomAccessStream();
        var encoder = await BitmapEncoder.CreateAsync(BitmapEncoder.PngEncoderId, stream);
        encoder.SetPixelData(BitmapPixelFormat.Bgra8, BitmapAlphaMode.Ignore, (uint)width, (uint)height, 96, 96, pixels);
        await encoder.FlushAsync();
        var bytes = new Windows.Storage.Streams.Buffer((uint)stream.Size);
        stream.Seek(0);
        await stream.ReadAsync(bytes, (uint)stream.Size, InputStreamOptions.None);
        Directory.CreateDirectory(Path.GetDirectoryName(path)!);
        await File.WriteAllBytesAsync(path, bytes.ToArray());
    }

    static (int, int, byte[]) Capture(nint window)
    {
        if (!GetWindowRect(window, out var rect)) throw new InvalidOperationException("no window rectangle");
        int width = rect.Right - rect.Left, height = rect.Bottom - rect.Top;
        var screen = GetDC(0);
        var memory = CreateCompatibleDC(screen);
        var bitmap = CreateCompatibleBitmap(screen, width, height);
        try
        {
            var old = SelectObject(memory, bitmap);
            const uint renderFullContent = 2;
            if (!PrintWindow(window, memory, renderFullContent)) throw new InvalidOperationException("PrintWindow failed");
            SelectObject(memory, old);
            var header = new BitmapInfoHeader { Size = 40, Width = width, Height = -height, Planes = 1, BitCount = 32 };
            var pixels = new byte[width * height * 4];
            if (GetDIBits(memory, bitmap, 0, (uint)height, pixels, ref header, 0) == 0)
                throw new InvalidOperationException("GetDIBits failed");
            return (width, height, pixels);
        }
        finally
        {
            DeleteObject(bitmap);
            DeleteDC(memory);
            ReleaseDC(0, screen);
        }
    }

    [StructLayout(LayoutKind.Sequential)]
    struct Rect { public int Left, Top, Right, Bottom; }

    // Followed in memory by nothing GetDIBits writes for 32 bits a pixel without compression.
    [StructLayout(LayoutKind.Sequential)]
    struct BitmapInfoHeader
    {
        public int Size, Width, Height;
        public short Planes, BitCount;
        public int Compression, SizeImage, XPelsPerMeter, YPelsPerMeter, ClrUsed, ClrImportant;
    }

    [DllImport("user32")] static extern bool GetWindowRect(nint window, out Rect rect);
    [DllImport("user32")] static extern bool PrintWindow(nint window, nint dc, uint flags);
    [DllImport("user32")] static extern nint GetDC(nint window);
    [DllImport("user32")] static extern int ReleaseDC(nint window, nint dc);
    [DllImport("gdi32")] static extern nint CreateCompatibleDC(nint dc);
    [DllImport("gdi32")] static extern nint CreateCompatibleBitmap(nint dc, int width, int height);
    [DllImport("gdi32")] static extern nint SelectObject(nint dc, nint item);
    [DllImport("gdi32")] static extern bool DeleteObject(nint item);
    [DllImport("gdi32")] static extern bool DeleteDC(nint dc);
    [DllImport("gdi32")] static extern int GetDIBits(nint dc, nint bitmap, uint start, uint lines, byte[] bits, ref BitmapInfoHeader info, uint usage);
}
