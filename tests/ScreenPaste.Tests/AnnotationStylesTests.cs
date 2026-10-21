using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;
using ScreenPaste.Editor;
using ScreenPaste.Rendering;
using Xunit;

namespace ScreenPaste.Tests;

/// <summary>
/// An annotation's look read back from its element and set again, which is how the toolbar
/// edits one after it was drawn: a rectangle's or ellipse's kind, fill, colour and width, a
/// line's colour, width and arrowheads, text's font, size, colour and style, a blur's kind and
/// strength, a number marker's size and colour, a magnifier's look. WPF elements need an STA
/// thread, hence <see cref="StaRunner"/>.
/// </summary>
public sealed class AnnotationStylesTests
{
    private static Color ColorOf(Brush? brush) => Assert.IsType<SolidColorBrush>(brush).Color;

    // ---------------------------------------------------------------- kinds ---

    [Fact]
    public void ToolOf_NamesTheToolWhoseOptionsEditTheAnnotation()
    {
        StaRunner.Run(() =>
        {
            Assert.Equal(ToolKind.Shape, AnnotationStyles.ToolOf(new Rectangle()));
            Assert.Equal(ToolKind.Shape, AnnotationStyles.ToolOf(new Ellipse()));
            Assert.Equal(ToolKind.Line, AnnotationStyles.ToolOf(new Path { Tag = new LineSpec(new[] { new Point(), new Point(5, 5) }, false, true) }));
            Assert.Equal(ToolKind.Text, AnnotationStyles.ToolOf(new TextBox()));
            Assert.Equal(ToolKind.Blur, AnnotationStyles.ToolOf(BlurEffects.Create(BlurKind.Mosaic, new Rect(0, 0, 20, 20), 8)));
            Assert.Equal(ToolKind.Number, AnnotationStyles.ToolOf(NumberMarker.Create(new NumberMarkerSpec(1, 28, Colors.Red), default)));
            Assert.Equal(ToolKind.Sticker, AnnotationStyles.ToolOf(new Image()));
            Assert.Null(AnnotationStyles.ToolOf(new Path()));   // no points to redraw it from
        });
    }

    // ---------------------------------------------------------------- shapes ---

    [Fact]
    public void ShapeStyleOf_ReadsKindFillColourAndWidth()
    {
        StaRunner.Run(() =>
        {
            var outline = new Rectangle { Fill = Brushes.Transparent, Stroke = new SolidColorBrush(Colors.Blue), StrokeThickness = 5 };
            var rounded = new Rectangle { RadiusX = 6, RadiusY = 6, Fill = new SolidColorBrush(Colors.Lime), StrokeThickness = 2 };
            var ellipse = new Ellipse { Fill = Brushes.Transparent, Stroke = new SolidColorBrush(Colors.Red), StrokeThickness = 3 };

            Assert.Equal(new ShapeStyle(ShapeKind.Rectangle, false, Colors.Blue, 5), AnnotationStyles.ShapeStyleOf(outline));
            Assert.Equal(new ShapeStyle(ShapeKind.RoundedRectangle, true, Colors.Lime, 2), AnnotationStyles.ShapeStyleOf(rounded));
            Assert.Equal(new ShapeStyle(ShapeKind.Ellipse, false, Colors.Red, 3), AnnotationStyles.ShapeStyleOf(ellipse));
            Assert.Null(AnnotationStyles.ShapeStyleOf(new Path()));
        });
    }

    [Fact]
    public void WithShapeStyle_RestylesTheSameShape_WhileItsKindAllowsIt()
    {
        StaRunner.Run(() =>
        {
            var shape = new Rectangle { Width = 60, Height = 30, Fill = Brushes.Transparent, Stroke = new SolidColorBrush(Colors.Red), StrokeThickness = 3 };

            var rounded = AnnotationStyles.WithShapeStyle(shape, new ShapeStyle(ShapeKind.RoundedRectangle, true, Colors.Blue, 7));

            Assert.Same(shape, rounded);
            Assert.Equal(10, shape.RadiusX);   // a third of the shorter side, at most 16
            Assert.Equal(Colors.Blue, ColorOf(shape.Fill));
            Assert.Null(shape.Stroke);
            Assert.Equal(new ShapeStyle(ShapeKind.RoundedRectangle, true, Colors.Blue, 7), AnnotationStyles.ShapeStyleOf(shape));
        });
    }

    [Fact]
    public void WithShapeStyle_TurningARectangleIntoAnEllipse_GivesANewShapeInItsPlace()
    {
        StaRunner.Run(() =>
        {
            var shape = new Rectangle { Width = 60, Height = 30, Fill = Brushes.Transparent, Stroke = new SolidColorBrush(Colors.Red), StrokeThickness = 3 };
            Canvas.SetLeft(shape, 12);
            Canvas.SetTop(shape, 8);
            shape.RenderTransform = new TranslateTransform(4, 5);

            var ellipse = Assert.IsType<Ellipse>(AnnotationStyles.WithShapeStyle(shape, new ShapeStyle(ShapeKind.Ellipse, false, Colors.Red, 3)));

            Assert.Equal(12, Canvas.GetLeft(ellipse));
            Assert.Equal(8, Canvas.GetTop(ellipse));
            Assert.Equal(60, ellipse.Width);
            Assert.Equal(30, ellipse.Height);
            var move = Assert.IsType<TranslateTransform>(ellipse.RenderTransform);
            Assert.Equal(4, move.X);
            Assert.NotSame(shape.RenderTransform, move);   // its own, so moving one leaves the other
            Assert.Equal(new ShapeStyle(ShapeKind.Ellipse, false, Colors.Red, 3), AnnotationStyles.ShapeStyleOf(ellipse));
        });
    }

    // ---------------------------------------------------------------- lines ---

    [Fact]
    public void SetLineStyle_RedrawsTheLineThroughItsPoints()
    {
        StaRunner.Run(() =>
        {
            var points = new[] { new Point(10, 10), new Point(90, 10) };
            var path = new Path { Tag = new LineSpec(points, false, true), Stroke = new SolidColorBrush(Colors.Red), StrokeThickness = 3 };

            AnnotationStyles.SetLineStyle(path, new LineStyle(Colors.Blue, 6, true, false));

            Assert.Equal(new LineStyle(Colors.Blue, 6, true, false), AnnotationStyles.LineStyleOf(path));
            Assert.Equal(Colors.Blue, ColorOf(path.Fill));   // the arrowheads are filled with it
            Assert.Same(points, ((LineSpec)path.Tag).Points);
            Assert.Equal(10, path.Data.Bounds.Left, 3);
        });
    }

    [Fact]
    public void SetLinePoints_MovesItsEnds_KeepingItsLook()
    {
        StaRunner.Run(() =>
        {
            var path = new Path { Tag = new LineSpec(new[] { new Point(10, 10), new Point(90, 10) }, false, false), Stroke = new SolidColorBrush(Colors.Red), StrokeThickness = 3 };
            AnnotationStyles.SetLineStyle(path, new LineStyle(Colors.Red, 3, false, false));

            AnnotationStyles.SetLinePoints(path, new[] { new Point(10, 10), new Point(10, 70) });

            Assert.Equal(new Point(10, 70), ((LineSpec)path.Tag).Points[1]);
            Assert.Equal(60, path.Data.Bounds.Height, 3);
            Assert.Equal(new LineStyle(Colors.Red, 3, false, false), AnnotationStyles.LineStyleOf(path));
        });
    }

    // ---------------------------------------------------------------- text ---

    [Fact]
    public void TextStyle_RoundTripsThroughATextBox()
    {
        StaRunner.Run(() =>
        {
            var box = new TextBox();
            var style = new TextStyle("Consolas", 40, Color.FromArgb(0x80, 1, 2, 3), Bold: true, Italic: false, Strikethrough: true);

            AnnotationStyles.SetTextStyle(box, style);

            Assert.Equal(style, AnnotationStyles.TextStyleOf(box));
            Assert.Equal(FontWeights.Bold, box.FontWeight);
        });
    }

    // ---------------------------------------------------------------- blur, number, magnifier ---

    [Fact]
    public void BlurSetSpec_ChangesTheKindAndStrength()
    {
        StaRunner.Run(() =>
        {
            var blur = (Canvas)BlurEffects.Create(BlurKind.Gaussian, new Rect(0, 0, 40, 40), 12);

            BlurEffects.SetSpec(blur, new BlurSpec(BlurKind.Mosaic, 20));

            Assert.Equal(new BlurSpec(BlurKind.Mosaic, 20), blur.Tag);
            var inner = Assert.IsType<Image>(blur.Children[0]);
            Assert.Null(inner.Effect);   // a mosaic is scaled, not blurred
            Assert.Equal(BitmapScalingMode.NearestNeighbor, RenderOptions.GetBitmapScalingMode(inner));

            BlurEffects.SetSpec(blur, new BlurSpec(BlurKind.Gaussian, 6));

            Assert.Equal(6, Assert.IsType<System.Windows.Media.Effects.BlurEffect>(inner.Effect).Radius);
        });
    }

    [Fact]
    public void NumberSetSpec_ResizesAboutItsCentre_AndRecolours()
    {
        StaRunner.Run(() =>
        {
            var marker = NumberMarker.Create(new NumberMarkerSpec(3, 28, Colors.Red), new Point(100, 50));

            NumberMarker.SetSpec(marker, new NumberMarkerSpec(3, 40, Colors.Yellow));

            Assert.Equal(40, marker.Width);
            Assert.Equal(80, Canvas.GetLeft(marker));   // still centred on (100, 50)
            Assert.Equal(30, Canvas.GetTop(marker));
            var grid = (Grid)marker;
            Assert.Equal(Colors.Yellow, ColorOf(((Ellipse)grid.Children[0]).Fill));
            Assert.Equal(Colors.Black, ColorOf(((TextBlock)grid.Children[1]).Foreground));   // black reads on yellow
            Assert.Equal(new NumberMarkerSpec(3, 40, Colors.Yellow), NumberMarker.SpecOf(marker));
        });
    }

    [Fact]
    public void MagnifierRestyle_KeepsItsSource_AndChangesItsLook()
    {
        StaRunner.Run(() =>
        {
            var source = new Rect(10, 10, 20, 20);
            var spec = new MagnifySpec(source, ShapeKind.Rectangle, 2, 3, Colors.Red, true, true, true, true);
            var host = (Canvas)MagnifyEffects.Create(spec, new Rect(0, 0, 400, 300));

            MagnifyEffects.Restyle(host, spec with { Source = default, Shape = ShapeKind.Ellipse, Zoom = 4, BorderColor = Colors.Blue, Shadow = false });

            var now = MagnifyEffects.SpecOf(host)!;
            Assert.Equal(source, now.Source);
            Assert.Equal(ShapeKind.Ellipse, now.Shape);
            Assert.Equal(4, now.Zoom);
            Assert.Equal(80, host.Width);   // source × zoom
            Assert.IsType<Ellipse>(host.Children[2]);
            Assert.Equal(Colors.Blue, ColorOf(((Shape)host.Children[2]).Stroke));
        });
    }
}
