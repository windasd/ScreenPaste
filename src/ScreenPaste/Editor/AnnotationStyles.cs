using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;
using ScreenPaste.Rendering;

namespace ScreenPaste.Editor;

/// <summary>The points a line or line strip runs through and its arrowheads; parked on its
/// Path's Tag, so it can be drawn again with another look or with its ends moved.</summary>
public sealed record LineSpec(IReadOnlyList<Point> Points, bool ArrowStart, bool ArrowEnd);

/// <summary>How a rectangle or ellipse annotation looks. A filled one keeps its width too, for
/// when it is made an outline again.</summary>
public sealed record ShapeStyle(ShapeKind Kind, bool Filled, Color Color, double Width);

/// <summary>How a line or arrow annotation looks.</summary>
public sealed record LineStyle(Color Color, double Width, bool ArrowStart, bool ArrowEnd);

/// <summary>How a text annotation looks.</summary>
public sealed record TextStyle(string Font, double Size, Color Color, bool Bold, bool Italic, bool Strikethrough);

/// <summary>
/// An annotation's look read back from its element and set again, so the toolbar can edit an
/// annotation after it was drawn: rectangles and ellipses (<see cref="ShapeStyle"/>), lines
/// (<see cref="LineStyle"/>) and text (<see cref="TextStyle"/>); blurs, number markers and
/// magnifiers keep a spec of their own on their Tag. Which tool's options edit an element is
/// <see cref="ToolOf"/>.
/// </summary>
public static class AnnotationStyles
{
    private const double MaxCornerRadius = 16;

    /// <summary>The tool whose toolbar options edit <paramref name="element"/>, or null for one
    /// the toolbar does not edit (a line drawn without its points).</summary>
    public static ToolKind? ToolOf(FrameworkElement element) => element switch
    {
        _ when MagnifyEffects.SpecOf(element) != null => ToolKind.Magnify,
        Canvas { Tag: BlurSpec } => ToolKind.Blur,
        Grid when NumberMarker.SpecOf(element) != null => ToolKind.Number,
        Path { Tag: LineSpec } => ToolKind.Line,
        Rectangle or Ellipse => ToolKind.Shape,
        TextBox => ToolKind.Text,
        Image => ToolKind.Sticker,
        _ => null,
    };

    // ---------------------------------------------------------------- shapes ---

    public static ShapeStyle? ShapeStyleOf(FrameworkElement element)
    {
        if (element is not (Rectangle or Ellipse)) return null;
        var shape = (Shape)element;
        var kind = shape is Ellipse ? ShapeKind.Ellipse
            : shape is Rectangle { RadiusX: > 0 } ? ShapeKind.RoundedRectangle
            : ShapeKind.Rectangle;
        bool filled = shape.Stroke == null;
        return new ShapeStyle(kind, filled, ColorOf(filled ? shape.Fill : shape.Stroke), shape.StrokeThickness);
    }

    /// <summary><paramref name="shape"/> in <paramref name="style"/>: the same shape restyled,
    /// or, when a rectangle has to become an ellipse or back, a new shape with its place, size
    /// and move, for the caller to put in its stead.</summary>
    public static Shape WithShapeStyle(Shape shape, ShapeStyle style)
    {
        bool ellipse = style.Kind == ShapeKind.Ellipse;
        var target = ellipse == shape is Ellipse ? shape : InPlaceOf(shape, ellipse ? new Ellipse() : new Rectangle());

        var brush = new SolidColorBrush(style.Color);
        if (style.Filled)
        {
            target.Fill = brush;
            target.Stroke = null;
        }
        else
        {
            target.Fill = Brushes.Transparent;   // hit-testable inside, as drawn
            target.Stroke = brush;
        }
        target.StrokeThickness = style.Width;   // kept on a filled shape too, which draws no stroke
        if (target is Rectangle rect)
            rect.RadiusX = rect.RadiusY = style.Kind == ShapeKind.RoundedRectangle ? CornerRadius(rect.Width, rect.Height) : 0;
        return target;
    }

    /// <summary>A rounded rectangle's corners: a third of its shorter side, at most 16 px.</summary>
    public static double CornerRadius(double width, double height) =>
        double.IsNaN(width) || double.IsNaN(height) ? 0 : Math.Min(MaxCornerRadius, Math.Min(width, height) / 3.0);

    private static Shape InPlaceOf(Shape original, Shape copy)
    {
        Canvas.SetLeft(copy, Canvas.GetLeft(original));
        Canvas.SetTop(copy, Canvas.GetTop(original));
        copy.Width = original.Width;
        copy.Height = original.Height;
        if (original.RenderTransform is TranslateTransform tt) copy.RenderTransform = new TranslateTransform(tt.X, tt.Y);
        return copy;
    }

    // ---------------------------------------------------------------- lines ---

    public static LineStyle? LineStyleOf(FrameworkElement element) =>
        element is Path { Tag: LineSpec spec } path
            ? new LineStyle(ColorOf(path.Stroke), path.StrokeThickness, spec.ArrowStart, spec.ArrowEnd)
            : null;

    /// <summary>Draw the line again through its points in <paramref name="style"/>.</summary>
    public static void SetLineStyle(Path path, LineStyle style)
    {
        if (path.Tag is not LineSpec spec) return;
        var brush = new SolidColorBrush(style.Color);
        path.Stroke = brush;
        path.Fill = brush;   // fills the arrowhead triangles
        path.StrokeThickness = style.Width;
        Draw(path, spec with { ArrowStart = style.ArrowStart, ArrowEnd = style.ArrowEnd });
    }

    /// <summary>Draw the line again through other points (its ends, a strip's corners), as it looks.</summary>
    public static void SetLinePoints(Path path, IReadOnlyList<Point> points)
    {
        if (path.Tag is LineSpec spec) Draw(path, spec with { Points = points });
    }

    private static void Draw(Path path, LineSpec spec)
    {
        path.Tag = spec;
        path.Data = ArrowGeometry.BuildPolyline(spec.Points, path.StrokeThickness, spec.ArrowStart, spec.ArrowEnd);
    }

    // ---------------------------------------------------------------- text ---

    public static TextStyle TextStyleOf(TextBox box) => new(
        box.FontFamily.Source,
        box.FontSize,
        ColorOf(box.Foreground),
        box.FontWeight == FontWeights.Bold,
        box.FontStyle == FontStyles.Italic,
        box.TextDecorations?.Any(d => d.Location == TextDecorationLocation.Strikethrough) == true);

    public static void SetTextStyle(TextBox box, TextStyle style)
    {
        try { box.FontFamily = new FontFamily(style.Font); }
        catch (ArgumentException) { /* an unreadable name keeps the current font */ }
        box.FontSize = style.Size;
        box.Foreground = new SolidColorBrush(style.Color);
        box.FontWeight = style.Bold ? FontWeights.Bold : FontWeights.Normal;
        box.FontStyle = style.Italic ? FontStyles.Italic : FontStyles.Normal;
        box.TextDecorations = style.Strikethrough ? TextDecorations.Strikethrough : null;
    }

    private static Color ColorOf(Brush? brush) => brush is SolidColorBrush solid ? solid.Color : Colors.Transparent;
}
