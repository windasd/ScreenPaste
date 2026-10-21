using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;
using ScreenPaste.Rendering;

namespace ScreenPaste.Editor;

/// <summary>
/// Resizing an annotation after it was drawn. Rectangles and ellipses, blurs, pasted images
/// and number markers have a box with 8 handles (<see cref="HandleGeometry"/>): <see cref="Of"/>
/// is where it shows, its move included, <see cref="Resize"/> what a handle drag makes of it,
/// <see cref="Set"/> puts it there. A pasted image and a number marker keep their shape. A line
/// has a handle on each of its points instead (<see cref="WithPoint"/>). Text is sized by its
/// font. Pure apart from the elements it reads and sets, so it is unit tested.
/// </summary>
public static class AnnotationFrames
{
    // Far enough that a handle drag never meets it: an annotation may sit partly off the region.
    private static readonly Rect Unbounded = new(-1e6, -1e6, 2e6, 2e6);

    /// <summary>Whether <paramref name="element"/> is resized by the handles of its box.</summary>
    public static bool IsResizable(FrameworkElement element) =>
        element is Rectangle or Ellipse or Image ||
        element is Canvas { Tag: BlurSpec } ||
        NumberMarker.SpecOf(element) != null;

    /// <summary>Whether a handle drag keeps its shape whatever the handle: a pasted image, and
    /// a number marker, which stays round. (Shift keeps any box's shape.)</summary>
    public static bool KeepsAspect(FrameworkElement element) =>
        element is Image || NumberMarker.SpecOf(element) != null;

    /// <summary>Where the box shows in its host, its move (TranslateTransform) included.</summary>
    public static Rect Of(FrameworkElement element)
    {
        var (tx, ty) = MoveOf(element);
        return new Rect(OrZero(Canvas.GetLeft(element)) + tx, OrZero(Canvas.GetTop(element)) + ty,
            OrZero(element.Width), OrZero(element.Height));
    }

    /// <summary>Show the box at <paramref name="frame"/>, keeping its move: a rounded
    /// rectangle's corners follow its size, a number marker's circle takes the shorter side.</summary>
    public static void Set(FrameworkElement element, Rect frame)
    {
        var (tx, ty) = MoveOf(element);
        if (NumberMarker.SpecOf(element) is { } spec)
        {
            double diameter = Math.Min(frame.Width, frame.Height);
            NumberMarker.SetSpec(element, spec with { Diameter = diameter });
            frame = new Rect(frame.X, frame.Y, diameter, diameter);
        }
        else
        {
            element.Width = frame.Width;
            element.Height = frame.Height;
            if (element is Rectangle { RadiusX: > 0 } rect)
                rect.RadiusX = rect.RadiusY = AnnotationStyles.CornerRadius(frame.Width, frame.Height);
        }
        Canvas.SetLeft(element, frame.X - tx);
        Canvas.SetTop(element, frame.Y - ty);
    }

    /// <summary><paramref name="start"/> after dragging handle <paramref name="handle"/> by
    /// <paramref name="drag"/>: free, or keeping its shape; never smaller than
    /// <paramref name="minSize"/> on a side nor, keeping its corner opposite the handle, larger
    /// than <paramref name="maxSize"/>.</summary>
    public static Rect Resize(Rect start, int handle, Vector drag, bool keepAspect, double minSize,
        double maxSize = double.PositiveInfinity)
    {
        var r = keepAspect
            ? HandleGeometry.DragEdgesAspect(start, handle, drag.X, drag.Y, minSize)
            : HandleGeometry.DragEdges(start, handle, drag.X, drag.Y, minSize, Unbounded);
        double longer = Math.Max(r.Width, r.Height);
        if (longer <= maxSize) return r;
        double scale = maxSize / longer;
        return HandleGeometry.ResizeAnchored(start, handle, r.Width * scale, r.Height * scale);
    }

    /// <summary><paramref name="points"/> with the one at <paramref name="index"/> moved to
    /// <paramref name="point"/>, as a new list.</summary>
    public static IReadOnlyList<Point> WithPoint(IReadOnlyList<Point> points, int index, Point point)
    {
        var moved = points.ToArray();
        moved[index] = point;
        return moved;
    }

    /// <summary>The point a line's point at <paramref name="index"/> snaps about (Shift): the
    /// one before it, or the second for the first.</summary>
    public static Point Neighbour(IReadOnlyList<Point> points, int index) =>
        index > 0 ? points[index - 1] : points[Math.Min(1, points.Count - 1)];

    private static (double X, double Y) MoveOf(UIElement element) =>
        element.RenderTransform is TranslateTransform tt ? (tt.X, tt.Y) : (0, 0);

    private static double OrZero(double value) => double.IsNaN(value) ? 0 : value;
}
