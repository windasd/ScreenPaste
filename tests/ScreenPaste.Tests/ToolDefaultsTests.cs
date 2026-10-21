using System.Windows.Media;
using ScreenPaste.Editor;
using ScreenPaste.Settings;
using Xunit;

namespace ScreenPaste.Tests;

/// <summary>
/// The capture's tool settings as each capture starts with them: read from settings.json, every
/// size held to its toolbar slider's range and every unreadable value back to its default, and
/// written back as the capture leaves, so the next one starts where this one ended.
/// </summary>
public sealed class ToolDefaultsTests
{
    private static readonly Color Red = Color.FromArgb(0xFF, 0xFF, 0x3B, 0x30);

    [Fact]
    public void FreshSettings_GiveTheToolbarsDefaults()
    {
        var d = ToolDefaults.From(new AppSettings());

        Assert.Equal(4, d.PenWidth);
        Assert.Equal(1.0, d.PenOpacity);
        Assert.Equal(Red, d.PenColor);
        Assert.Equal(18, d.HighlighterWidth);
        Assert.Equal(0.45, d.HighlighterOpacity);
        Assert.Equal(BlurKind.Gaussian, d.BlurKind);
        Assert.Equal(12, d.GaussianStrength);
        Assert.Equal(12, d.MosaicStrength);
        Assert.Equal("Segoe UI", d.TextFont);
        Assert.Equal(24, d.TextSize);
        Assert.Equal(ShapeKind.Rectangle, d.ShapeKind);
        Assert.Equal(3, d.ShapeWidth);
        Assert.Equal(3, d.LineWidth);
        Assert.False(d.LineArrowStart);
        Assert.True(d.LineArrowEnd);
        Assert.Equal(28, d.NumberSize);
        Assert.Equal(16, d.EraserWidth);
        Assert.Equal(ShapeKind.RoundedRectangle, d.MagnifyShape);
        Assert.Equal(2.5, d.MagnifyZoom);
        Assert.Equal(3, d.MagnifyBorderWidth);
        Assert.True(d.MagnifyConnector);
    }

    [Fact]
    public void SizesOutsideTheirSliders_AreHeldToTheirRanges()
    {
        var d = ToolDefaults.From(new AppSettings
        {
            PenWidth = 100, HighlighterWidth = 0, PenOpacity = 0, HighlighterOpacity = 3,
            GaussianStrength = 1, MosaicStrength = 99, TextSize = 2, ShapeWidth = 50, LineWidth = -4,
            NumberSize = 500, EraserWidth = 1, MagnifyZoom = 50, MagnifyBorderWidth = 40,
        });

        Assert.Equal(40, d.PenWidth);
        Assert.Equal(1, d.HighlighterWidth);
        Assert.Equal(0.1, d.PenOpacity);
        Assert.Equal(1.0, d.HighlighterOpacity);
        Assert.Equal(2, d.GaussianStrength);
        Assert.Equal(40, d.MosaicStrength);
        Assert.Equal(10, d.TextSize);
        Assert.Equal(20, d.ShapeWidth);
        Assert.Equal(1, d.LineWidth);
        Assert.Equal(64, d.NumberSize);
        Assert.Equal(4, d.EraserWidth);
        Assert.Equal(10, d.MagnifyZoom);
        Assert.Equal(12, d.MagnifyBorderWidth);
    }

    [Fact]
    public void UnreadableValues_FallBackToTheDefaults()
    {
        var d = ToolDefaults.From(new AppSettings
        {
            PenWidth = double.NaN, TextSize = double.PositiveInfinity, MagnifyZoom = double.NaN,
            BlurKind = "Pixelate", ShapeKind = "7", MagnifyShape = "", TextFont = "  ",
            PenColor = "not a colour", HighlighterColor = "", LineColor = "#12",
        });

        Assert.Equal(4, d.PenWidth);
        Assert.Equal(24, d.TextSize);
        Assert.Equal(2.5, d.MagnifyZoom);
        Assert.Equal(BlurKind.Gaussian, d.BlurKind);
        Assert.Equal(ShapeKind.Rectangle, d.ShapeKind);
        Assert.Equal(ShapeKind.RoundedRectangle, d.MagnifyShape);
        Assert.Equal("Segoe UI", d.TextFont);
        Assert.Equal(Red, d.PenColor);
        Assert.Equal(Color.FromArgb(0xFF, 0xFF, 0xEB, 0x3B), d.HighlighterColor);
        Assert.Equal(Red, d.LineColor);
    }

    [Fact]
    public void WriteTo_ThenFrom_GivesTheSameDefaults()
    {
        var d = ToolDefaults.From(new AppSettings()) with
        {
            PenWidth = 9, PenColor = Colors.Lime, BlurKind = BlurKind.Mosaic, GaussianStrength = 6, MosaicStrength = 20,
            TextFont = "Consolas", TextSize = 40, TextBold = true, ShapeKind = ShapeKind.Ellipse, ShapeFilled = true,
            ShapeColor = Color.FromArgb(0x80, 1, 2, 3), LineArrowStart = true, LineArrowEnd = false, NumberSize = 40,
            EraserWidth = 30, MagnifyShape = ShapeKind.Ellipse, MagnifyZoom = 4, MagnifySmooth = false,
        };
        var settings = new AppSettings();

        d.WriteTo(settings);

        Assert.Equal(d, ToolDefaults.From(settings));
        Assert.Equal("#80010203", settings.ShapeColor);
        Assert.Equal("Mosaic", settings.BlurKind);
    }

    [Fact]
    public void GaussianAndMosaic_KeepTheirOwnStrengths()
    {
        var settings = new AppSettings();

        (ToolDefaults.From(settings) with { GaussianStrength = 8, MosaicStrength = 24 }).WriteTo(settings);

        Assert.Equal(8, settings.GaussianStrength);
        Assert.Equal(24, settings.MosaicStrength);
    }

    [Fact]
    public void Merge_TakesWhatWasEdited_OnTopOfTheValuesSavedMeanwhile()
    {
        var start = ToolDefaults.From(new AppSettings());
        var edited = start with { PenWidth = 10, BlurKind = BlurKind.Mosaic, TextColor = Colors.Blue };
        var current = start with { PenWidth = 6, TextSize = 40 };   // a capture closed meanwhile

        var merged = ToolDefaults.Merge(start, edited, current);

        Assert.Equal(10, merged.PenWidth);              // edited here: this wins
        Assert.Equal(BlurKind.Mosaic, merged.BlurKind);
        Assert.Equal(Colors.Blue, merged.TextColor);
        Assert.Equal(40, merged.TextSize);              // not edited here: the saved value stays
    }

    [Fact]
    public void Merge_WithNothingEdited_KeepsTheValuesSavedMeanwhile()
    {
        var start = ToolDefaults.From(new AppSettings());
        var current = start with { LineWidth = 7, MagnifyZoom = 4 };

        Assert.Equal(current, ToolDefaults.Merge(start, start, current));
    }

    [Fact]
    public void Equality_TellsWhetherAnythingChanged()
    {
        var settings = new AppSettings();
        var loaded = ToolDefaults.From(settings);

        Assert.Equal(loaded, ToolDefaults.From(settings));
        Assert.NotEqual(loaded, loaded with { LineWidth = 4 });
        Assert.NotEqual(loaded, loaded with { TextColor = Colors.Blue });
    }
}
