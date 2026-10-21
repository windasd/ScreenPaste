using System.Reflection;
using System.Windows.Media;
using ScreenPaste.Rendering;
using ScreenPaste.Settings;

namespace ScreenPaste.Editor;

/// <summary>
/// The capture toolbar's settings as a capture starts with them (<see cref="From"/>: read from
/// settings.json, each size held to its slider's range, anything unreadable back to its
/// default) and as it leaves them (<see cref="WriteTo"/>), so the next capture starts where this
/// one ended; the Settings window edits the same values. A record, so comparing what a capture
/// started with and ends with tells whether there is anything to save. Pure, so it is unit tested.
/// </summary>
public sealed record ToolDefaults
{
    private static readonly AppSettings Factory = new();

    public double PenWidth { get; init; }
    public double PenOpacity { get; init; }
    public Color PenColor { get; init; }

    public double HighlighterWidth { get; init; }
    public double HighlighterOpacity { get; init; }
    public Color HighlighterColor { get; init; }

    public BlurKind BlurKind { get; init; }
    public double GaussianStrength { get; init; }
    public double MosaicStrength { get; init; }

    public string TextFont { get; init; } = "";
    public double TextSize { get; init; }
    public Color TextColor { get; init; }
    public bool TextBold { get; init; }
    public bool TextItalic { get; init; }
    public bool TextStrikethrough { get; init; }

    public ShapeKind ShapeKind { get; init; }
    public bool ShapeFilled { get; init; }
    public Color ShapeColor { get; init; }
    public double ShapeWidth { get; init; }

    public double LineWidth { get; init; }
    public Color LineColor { get; init; }
    public bool LineArrowStart { get; init; }
    public bool LineArrowEnd { get; init; }

    public double NumberSize { get; init; }
    public double EraserWidth { get; init; }

    public ShapeKind MagnifyShape { get; init; }
    public double MagnifyZoom { get; init; }
    public double MagnifyBorderWidth { get; init; }
    public Color MagnifyBorderColor { get; init; }
    public bool MagnifyConnector { get; init; }
    public bool MagnifyShadow { get; init; }
    public bool MagnifySmooth { get; init; }
    public bool MagnifyIncludeAnnotations { get; init; }

    public static ToolDefaults From(AppSettings s) => new()
    {
        PenWidth = Size(ToolKind.MarkerPen, s.PenWidth, Factory.PenWidth),
        PenOpacity = Opacity(s.PenOpacity, Factory.PenOpacity),
        PenColor = ColorOf(s.PenColor, Factory.PenColor),
        HighlighterWidth = Size(ToolKind.Highlighter, s.HighlighterWidth, Factory.HighlighterWidth),
        HighlighterOpacity = Opacity(s.HighlighterOpacity, Factory.HighlighterOpacity),
        HighlighterColor = ColorOf(s.HighlighterColor, Factory.HighlighterColor),
        BlurKind = KindOf(s.BlurKind, BlurKind.Gaussian),
        GaussianStrength = Size(ToolKind.Blur, s.GaussianStrength, Factory.GaussianStrength),
        MosaicStrength = Size(ToolKind.Blur, s.MosaicStrength, Factory.MosaicStrength),
        TextFont = string.IsNullOrWhiteSpace(s.TextFont) ? Factory.TextFont : s.TextFont.Trim(),
        TextSize = Size(ToolKind.Text, s.TextSize, Factory.TextSize),
        TextColor = ColorOf(s.TextColor, Factory.TextColor),
        TextBold = s.TextBold,
        TextItalic = s.TextItalic,
        TextStrikethrough = s.TextStrikethrough,
        ShapeKind = KindOf(s.ShapeKind, ShapeKind.Rectangle),
        ShapeFilled = s.ShapeFilled,
        ShapeColor = ColorOf(s.ShapeColor, Factory.ShapeColor),
        ShapeWidth = Size(ToolKind.Shape, s.ShapeWidth, Factory.ShapeWidth),
        LineWidth = Size(ToolKind.Line, s.LineWidth, Factory.LineWidth),
        LineColor = ColorOf(s.LineColor, Factory.LineColor),
        LineArrowStart = s.LineArrowStart,
        LineArrowEnd = s.LineArrowEnd,
        NumberSize = Size(ToolKind.Number, s.NumberSize, Factory.NumberSize),
        EraserWidth = Size(ToolKind.Eraser, s.EraserWidth, Factory.EraserWidth),
        MagnifyShape = KindOf(s.MagnifyShape, ShapeKind.RoundedRectangle),
        MagnifyZoom = Clamp(s.MagnifyZoom, MagnifyEffects.MinZoom, MagnifyEffects.MaxZoom, Factory.MagnifyZoom),
        MagnifyBorderWidth = Size(ToolKind.Magnify, s.MagnifyBorderWidth, Factory.MagnifyBorderWidth),
        MagnifyBorderColor = ColorOf(s.MagnifyBorderColor, Factory.MagnifyBorderColor),
        MagnifyConnector = s.MagnifyConnector,
        MagnifyShadow = s.MagnifyShadow,
        MagnifySmooth = s.MagnifySmooth,
        MagnifyIncludeAnnotations = s.MagnifyIncludeAnnotations,
    };

    public void WriteTo(AppSettings s)
    {
        s.PenWidth = PenWidth;
        s.PenOpacity = PenOpacity;
        s.PenColor = Hex(PenColor);
        s.HighlighterWidth = HighlighterWidth;
        s.HighlighterOpacity = HighlighterOpacity;
        s.HighlighterColor = Hex(HighlighterColor);
        s.BlurKind = BlurKind.ToString();
        s.GaussianStrength = GaussianStrength;
        s.MosaicStrength = MosaicStrength;
        s.TextFont = TextFont;
        s.TextSize = TextSize;
        s.TextColor = Hex(TextColor);
        s.TextBold = TextBold;
        s.TextItalic = TextItalic;
        s.TextStrikethrough = TextStrikethrough;
        s.ShapeKind = ShapeKind.ToString();
        s.ShapeFilled = ShapeFilled;
        s.ShapeColor = Hex(ShapeColor);
        s.ShapeWidth = ShapeWidth;
        s.LineWidth = LineWidth;
        s.LineColor = Hex(LineColor);
        s.LineArrowStart = LineArrowStart;
        s.LineArrowEnd = LineArrowEnd;
        s.NumberSize = NumberSize;
        s.EraserWidth = EraserWidth;
        s.MagnifyShape = MagnifyShape.ToString();
        s.MagnifyZoom = MagnifyZoom;
        s.MagnifyBorderWidth = MagnifyBorderWidth;
        s.MagnifyBorderColor = Hex(MagnifyBorderColor);
        s.MagnifyConnector = MagnifyConnector;
        s.MagnifyShadow = MagnifyShadow;
        s.MagnifySmooth = MagnifySmooth;
        s.MagnifyIncludeAnnotations = MagnifyIncludeAnnotations;
    }

    /// <summary>The values <paramref name="edited"/> changed from <paramref name="start"/>, on
    /// top of <paramref name="current"/>: what a capture or the Settings window saves, so neither
    /// puts back what the other saved meanwhile.</summary>
    public static ToolDefaults Merge(ToolDefaults start, ToolDefaults edited, ToolDefaults current)
    {
        var merged = current with { };   // a copy of our own, filled in below
        foreach (var property in Properties)
        {
            var value = property.GetValue(edited);
            if (!Equals(property.GetValue(start), value)) property.SetValue(merged, value);
        }
        return merged;
    }

    private static readonly PropertyInfo[] Properties =
        typeof(ToolDefaults).GetProperties(BindingFlags.Public | BindingFlags.Instance);

    /// <summary>"#AARRGGBB", as settings.json writes a colour.</summary>
    public static string Hex(Color c) => $"#{c.A:X2}{c.R:X2}{c.G:X2}{c.B:X2}";

    /// <summary>A colour from settings.json text, or <paramref name="fallback"/>'s when it is not one.</summary>
    public static Color ColorOf(string? text, string fallback)
    {
        try
        {
            if (!string.IsNullOrWhiteSpace(text) && ColorConverter.ConvertFromString(text) is Color c) return c;
        }
        catch (FormatException) { }
        catch (NotSupportedException) { }
        return (Color)ColorConverter.ConvertFromString(fallback);
    }

    /// <summary>A width, size or strength held to the tool's slider (<see cref="PenSizeStep.RangeOf"/>).</summary>
    private static double Size(ToolKind tool, double value, double fallback)
    {
        var range = PenSizeStep.RangeOf(tool)!.Value;
        return Clamp(value, range.Min, range.Max, fallback);
    }

    private static double Opacity(double value, double fallback) =>
        Clamp(value, PenSizeStep.OpacityRange.Min, PenSizeStep.OpacityRange.Max, fallback);

    private static double Clamp(double value, double min, double max, double fallback) =>
        double.IsFinite(value) ? Math.Clamp(value, min, max) : fallback;

    /// <summary>A kind by its name; a number ("1") or an unknown name is <paramref name="fallback"/>.</summary>
    private static T KindOf<T>(string? text, T fallback) where T : struct, Enum =>
        Enum.TryParse<T>(text, out var kind) && Enum.IsDefined(kind) && !char.IsDigit(text!.TrimStart()[0]) ? kind : fallback;
}
