using System.Windows;
using System.Windows.Controls;
using System.Windows.Input;
using System.Windows.Media;
using System.Windows.Shapes;
using ScreenPaste.Editor;
using ScreenPaste.Rendering;
using ScreenPaste.Settings;

namespace ScreenPaste.Capture;

/// <summary>
/// Reshaping the selected annotation by handles. A rectangle or ellipse, a blur, a pasted
/// image or a number marker gets 8 handles around its box; Shift keeps its shape, which a
/// pasted image and a number marker always do (<see cref="AnnotationFrames"/>). A line or line
/// strip gets a handle on each of its points, which lengthens, shortens or turns it; Shift
/// snaps the dragged segment to 45°. One drag is one undo step, and Esc puts it back.
///
/// The handles live in their own layer beside EditLayer, like the magnifier's source handles,
/// so a press on one never tunnels into EditLayer's annotation grab.
/// </summary>
public partial class CaptureOverlayWindow
{
    private const double MinBlurSize = 6;
    private const double MinStickerSize = 16;

    private readonly List<Rectangle> _boxHandles = new();
    private readonly List<Ellipse> _pointHandles = new();
    private FrameworkElement? _handleTarget;        // the annotation a handle drag reshapes
    private int _handleIndex;                       // the box handle (HandleGeometry) or the line's point
    private Point _handleGrab;                      // RootCanvas px at the press
    private Rect _handleStartFrame;
    private IReadOnlyList<Point>? _handleStartPoints;

    /// <summary>Park the handles on the selected annotation, or hide them.</summary>
    private void LayoutAnnotationHandles()
    {
        var el = _phase == Phase.Editing ? _selected : null;
        if (el is Path { Tag: LineSpec spec } path) ShowPointHandles(path, spec.Points);
        else if (el != null && AnnotationFrames.IsResizable(el)) ShowBoxHandles(AnnotationFrames.Of(el));
        else AnnotationHandleLayer.Visibility = Visibility.Collapsed;
    }

    private void ShowBoxHandles(Rect frame)
    {
        EnsureBoxHandles();
        foreach (var h in _pointHandles) h.Visibility = Visibility.Collapsed;
        // Ringing the box rather than straddling it leaves a small annotation grabbable inside.
        var at = HandleGeometry.Place(OnCanvas(frame), HandleSize, outside: true);
        for (int i = 0; i < HandleGeometry.Count; i++)
        {
            Canvas.SetLeft(_boxHandles[i], at[i].X);
            Canvas.SetTop(_boxHandles[i], at[i].Y);
            _boxHandles[i].Visibility = Visibility.Visible;
        }
        AnnotationHandleLayer.Visibility = Visibility.Visible;
    }

    private void ShowPointHandles(Path path, IReadOnlyList<Point> points)
    {
        foreach (var h in _boxHandles) h.Visibility = Visibility.Collapsed;
        while (_pointHandles.Count < points.Count) _pointHandles.Add(NewPointHandle(_pointHandles.Count));
        var (tx, ty) = path.RenderTransform is TranslateTransform tt ? (tt.X, tt.Y) : (0.0, 0.0);
        for (int i = 0; i < _pointHandles.Count; i++)
        {
            var h = _pointHandles[i];
            if (i >= points.Count)
            {
                h.Visibility = Visibility.Collapsed;
                continue;
            }
            Canvas.SetLeft(h, _selection.X + points[i].X + tx - HandleSize / 2.0);
            Canvas.SetTop(h, _selection.Y + points[i].Y + ty - HandleSize / 2.0);
            h.Visibility = Visibility.Visible;
        }
        AnnotationHandleLayer.Visibility = Visibility.Visible;
    }

    /// <summary>A region-local rect on RootCanvas, where the handles are.</summary>
    private Rect OnCanvas(Rect r) => new(_selection.X + r.X, _selection.Y + r.Y, r.Width, r.Height);

    private void EnsureBoxHandles()
    {
        if (_boxHandles.Count > 0) return;
        Cursor[] cursors =
        {
            Cursors.SizeNWSE, Cursors.SizeNS, Cursors.SizeNESW,
            Cursors.SizeWE,                   Cursors.SizeWE,
            Cursors.SizeNESW, Cursors.SizeNS, Cursors.SizeNWSE,
        };
        for (int i = 0; i < HandleGeometry.Count; i++)
        {
            var h = new Rectangle { Width = HandleSize, Height = HandleSize, Cursor = cursors[i] };
            _boxHandles.Add(Wire(h, i));
        }
    }

    private Ellipse NewPointHandle(int index) =>
        Wire(new Ellipse { Width = HandleSize, Height = HandleSize, Cursor = Cursors.SizeAll }, index);

    private T Wire<T>(T handle, int index) where T : Shape
    {
        handle.Fill = Brushes.White;
        handle.Stroke = new SolidColorBrush(Theme.Accent);
        handle.StrokeThickness = 2;
        handle.Tag = index;
        handle.MouseLeftButtonDown += AnnotationHandle_MouseDown;
        handle.MouseMove += AnnotationHandle_MouseMove;
        handle.MouseLeftButtonUp += AnnotationHandle_MouseUp;
        handle.LostMouseCapture += (_, _) => FinishHandleDrag();
        AnnotationHandleLayer.Children.Add(handle);
        return handle;
    }

    // ---------------------------------------------------------------- drag ---

    private void AnnotationHandle_MouseDown(object sender, MouseButtonEventArgs e)
    {
        if (sender is not Shape h || _phase != Phase.Editing || _selected is not { } el) return;
        _handleTarget = el;
        _handleIndex = (int)h.Tag!;
        _handleGrab = e.GetPosition(RootCanvas);
        _handleStartPoints = el is Path { Tag: LineSpec spec } ? spec.Points : null;
        _handleStartFrame = AnnotationFrames.Of(el);
        h.CaptureMouse();
        e.Handled = true;
    }

    private void AnnotationHandle_MouseMove(object sender, MouseEventArgs e)
    {
        if (_handleTarget is not { } el) return;
        var drag = e.GetPosition(RootCanvas) - _handleGrab;
        if (el is Path path && _handleStartPoints is { } points)
        {
            var p = points[_handleIndex] + drag;
            if (ShiftHeld()) p = ArrowGeometry.SnapTo45(AnnotationFrames.Neighbour(points, _handleIndex), p);
            AnnotationStyles.SetLinePoints(path, AnnotationFrames.WithPoint(points, _handleIndex, p));
        }
        else
        {
            var (min, max) = SizeLimits(el);
            bool keepAspect = AnnotationFrames.KeepsAspect(el) || ShiftHeld();
            AnnotationFrames.Set(el, AnnotationFrames.Resize(_handleStartFrame, _handleIndex, drag, keepAspect, min, max));
            AfterReshape(el);
        }
        UpdateSelectionBox();
    }

    private void AnnotationHandle_MouseUp(object sender, MouseButtonEventArgs e)
    {
        if (_handleTarget == null) return;
        e.Handled = true;
        (sender as UIElement)?.ReleaseMouseCapture();   // its LostMouseCapture records the drag
        FinishHandleDrag();
    }

    /// <summary>The drag is over (button up, or the capture was lost): one undo step, if it
    /// changed anything. A number marker's new size becomes the tool's, as its slider's would.</summary>
    private void FinishHandleDrag()
    {
        if (_handleTarget is not { } el) return;
        _handleTarget = null;

        if (el is Path path && _handleStartPoints is { } before)
        {
            _handleStartPoints = null;
            var after = ((LineSpec)path.Tag).Points;
            if (after.SequenceEqual(before)) return;
            _history.Push(
                undo: () => AnnotationStyles.SetLinePoints(path, before),
                redo: () => AnnotationStyles.SetLinePoints(path, after));
            return;
        }

        var start = _handleStartFrame;
        var now = AnnotationFrames.Of(el);
        if (now == start) return;
        if (NumberMarker.SpecOf(el) is { } number) _numberSize = number.Diameter;
        void Set(Rect frame)
        {
            AnnotationFrames.Set(el, frame);
            AfterReshape(el);
        }
        _history.Push(undo: () => Set(start), redo: () => Set(now));
    }

    /// <summary>Esc during a handle drag: put the annotation back as it was. False when no
    /// handle is being dragged.</summary>
    private bool CancelAnnotationHandleDrag()
    {
        if (_handleTarget is not { } el) return false;
        _handleTarget = null;   // before the release, whose LostMouseCapture would record it
        Mouse.Capture(null);
        if (el is Path path && _handleStartPoints is { } points) AnnotationStyles.SetLinePoints(path, points);
        else
        {
            AnnotationFrames.Set(el, _handleStartFrame);
            AfterReshape(el);
        }
        _handleStartPoints = null;
        UpdateSelectionBox();
        return true;
    }

    /// <summary>Catch up after a resize: the layout the selection box reads, and a blur's
    /// pixels, which are those beneath its new box.</summary>
    private void AfterReshape(FrameworkElement el)
    {
        (el.Parent as UIElement)?.UpdateLayout();
        if (el.Parent == BlurHost) BlurEffects.Resample(el, BlurBeneath());
    }

    /// <summary>How small, and how large, a handle drag may make <paramref name="el"/>.</summary>
    private static (double Min, double Max) SizeLimits(FrameworkElement el)
    {
        if (NumberMarker.SpecOf(el) != null)
        {
            var range = PenSizeStep.RangeOf(ToolKind.Number)!.Value;   // the size slider's range
            return (range.Min, range.Max);
        }
        return el switch
        {
            Image => (MinStickerSize, double.PositiveInfinity),
            Canvas => (MinBlurSize, double.PositiveInfinity),
            _ => (MinShapeSize, double.PositiveInfinity),
        };
    }
}
