using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;
using ScreenPaste.Editor;
using ScreenPaste.Rendering;
using Xunit;

namespace ScreenPaste.Tests;

/// <summary>
/// Resizing an annotation by the handles around it, and moving a line's ends: which kinds have
/// a box, where it is (its move included), how a handle drag changes it (a pasted image and a
/// number marker keep their shape, a number marker stays within its size range), and a line's
/// points. WPF elements need an STA thread, hence <see cref="StaRunner"/>.
/// </summary>
public sealed class AnnotationFramesTests
{
    private const int NW = 0, E = 4, SE = 7;

    private static T Placed<T>(T element, double x, double y, double w, double h, double tx = 0, double ty = 0) where T : FrameworkElement
    {
        Canvas.SetLeft(element, x);
        Canvas.SetTop(element, y);
        element.Width = w;
        element.Height = h;
        if (tx != 0 || ty != 0) element.RenderTransform = new TranslateTransform(tx, ty);
        return element;
    }

    [Fact]
    public void IsResizable_ByItsBox_ShapesBlursImagesAndNumberMarkers()
    {
        StaRunner.Run(() =>
        {
            Assert.True(AnnotationFrames.IsResizable(new Rectangle()));
            Assert.True(AnnotationFrames.IsResizable(new Ellipse()));
            Assert.True(AnnotationFrames.IsResizable(BlurEffects.Create(BlurKind.Mosaic, new Rect(0, 0, 20, 20), 8)));
            Assert.True(AnnotationFrames.IsResizable(new Image()));
            Assert.True(AnnotationFrames.IsResizable(NumberMarker.Create(new NumberMarkerSpec(1, 28, Colors.Red), default)));
            Assert.False(AnnotationFrames.IsResizable(new TextBox()));   // text is sized by its font
            Assert.False(AnnotationFrames.IsResizable(new Path()));      // a line moves its ends instead
        });
    }

    [Fact]
    public void Of_IsWhereItShows_ItsMoveIncluded()
    {
        StaRunner.Run(() =>
        {
            var shape = Placed(new Rectangle(), 10, 20, 60, 30, tx: 5, ty: -4);

            Assert.Equal(new Rect(15, 16, 60, 30), AnnotationFrames.Of(shape));
        });
    }

    [Fact]
    public void Set_PlacesItThere_KeepingItsMove()
    {
        StaRunner.Run(() =>
        {
            var shape = Placed(new Rectangle { RadiusX = 6, RadiusY = 6 }, 10, 20, 60, 30, tx: 5, ty: -4);

            AnnotationFrames.Set(shape, new Rect(0, 0, 90, 45));

            Assert.Equal(new Rect(0, 0, 90, 45), AnnotationFrames.Of(shape));
            Assert.Equal(5, ((TranslateTransform)shape.RenderTransform).X);
            Assert.Equal(15, shape.RadiusX);   // a rounded rectangle's corners follow its size
        });
    }

    [Fact]
    public void Set_ANumberMarker_ResizesItsCircle()
    {
        StaRunner.Run(() =>
        {
            var marker = NumberMarker.Create(new NumberMarkerSpec(4, 28, Colors.Red), new Point(50, 50));

            AnnotationFrames.Set(marker, new Rect(30, 30, 40, 40));

            Assert.Equal(40, NumberMarker.SpecOf(marker)!.Diameter);
            Assert.Equal(new Rect(30, 30, 40, 40), AnnotationFrames.Of(marker));
        });
    }

    [Fact]
    public void Resize_ACornerHandle_MovesItsCorner()
    {
        var start = new Rect(10, 10, 60, 30);

        Assert.Equal(new Rect(10, 10, 80, 50), AnnotationFrames.Resize(start, SE, new Vector(20, 20), keepAspect: false, minSize: 4));
        Assert.Equal(new Rect(0, 5, 70, 35), AnnotationFrames.Resize(start, NW, new Vector(-10, -5), keepAspect: false, minSize: 4));
        Assert.Equal(new Rect(10, 10, 4, 30), AnnotationFrames.Resize(start, E, new Vector(-100, 0), keepAspect: false, minSize: 4));
    }

    [Fact]
    public void Resize_KeepingAspect_ScalesBothSides()
    {
        var start = new Rect(10, 10, 60, 30);

        var r = AnnotationFrames.Resize(start, SE, new Vector(60, 0), keepAspect: true, minSize: 4);

        Assert.Equal(new Rect(10, 10, 120, 60), r);
    }

    [Fact]
    public void Resize_WithAMaximum_StopsThere_AtTheAnchoredCorner()
    {
        var start = new Rect(10, 10, 40, 40);

        var r = AnnotationFrames.Resize(start, NW, new Vector(-100, -100), keepAspect: true, minSize: 16, maxSize: 64);

        Assert.Equal(new Rect(-14, -14, 64, 64), r);   // the SE corner stays at (50, 50)
    }

    [Fact]
    public void WithPoint_MovesOnePoint_LeavingTheOriginal()
    {
        var points = new[] { new Point(0, 0), new Point(50, 0), new Point(50, 50) };

        var moved = AnnotationFrames.WithPoint(points, 1, new Point(60, 10));

        Assert.Equal(new[] { new Point(0, 0), new Point(60, 10), new Point(50, 50) }, moved);
        Assert.Equal(new Point(50, 0), points[1]);
    }

    [Fact]
    public void Neighbour_IsThePointBefore_OrAfterForTheFirst()
    {
        var points = new[] { new Point(0, 0), new Point(50, 0), new Point(50, 50) };

        Assert.Equal(new Point(50, 0), AnnotationFrames.Neighbour(points, 0));
        Assert.Equal(new Point(0, 0), AnnotationFrames.Neighbour(points, 1));
        Assert.Equal(new Point(50, 0), AnnotationFrames.Neighbour(points, 2));
    }
}
