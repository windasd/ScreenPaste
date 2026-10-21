using ScreenPaste.Editor;

namespace ScreenPaste.Capture;

/// <summary>
/// The tools' settings across captures (<see cref="ToolDefaults"/>): each capture starts with
/// the values the last one ended with, or those set in the Settings window, and whatever the
/// toolbar changed is saved as the overlay closes, however it closes (an output, Esc, the close
/// button, a right-click). Gaussian blur and mosaic keep a strength each.
/// </summary>
public partial class CaptureOverlayWindow
{
    private readonly ToolDefaults _startDefaults;
    private double _gaussianStrength, _mosaicStrength;

    /// <summary>The blur slider's value: the current blur kind's own strength.</summary>
    private double BlurStrength
    {
        get => _blurKind == BlurKind.Mosaic ? _mosaicStrength : _gaussianStrength;
        set
        {
            if (_blurKind == BlurKind.Mosaic) _mosaicStrength = value;
            else _gaussianStrength = value;
        }
    }

    private void ApplyDefaults(ToolDefaults d)
    {
        _penWidth = d.PenWidth;
        _penOpacity = d.PenOpacity;
        _penColor = d.PenColor;
        _hlWidth = d.HighlighterWidth;
        _hlOpacity = d.HighlighterOpacity;
        _hlColor = d.HighlighterColor;
        _blurKind = d.BlurKind;
        _gaussianStrength = d.GaussianStrength;
        _mosaicStrength = d.MosaicStrength;
        _textFont = d.TextFont;
        _textSize = d.TextSize;
        _textColor = d.TextColor;
        _textBold = d.TextBold;
        _textItalic = d.TextItalic;
        _textStrike = d.TextStrikethrough;
        _shapeKind = d.ShapeKind;
        _shapeFilled = d.ShapeFilled;
        _shapeColor = d.ShapeColor;
        _shapeWidth = d.ShapeWidth;
        _lineColor = d.LineColor;
        _lineWidth = d.LineWidth;
        _lineArrowStart = d.LineArrowStart;
        _lineArrowEnd = d.LineArrowEnd;
        _numberSize = d.NumberSize;
        _eraserWidth = d.EraserWidth;
        _magnifyShape = d.MagnifyShape;
        _magnifyZoom = d.MagnifyZoom;
        _magnifyBorderWidth = d.MagnifyBorderWidth;
        _magnifyBorderColor = d.MagnifyBorderColor;
        _magnifyConnector = d.MagnifyConnector;
        _magnifyShadow = d.MagnifyShadow;
        _magnifySmooth = d.MagnifySmooth;
        _magnifyWithAnnotations = d.MagnifyIncludeAnnotations;
    }

    private ToolDefaults CurrentDefaults() => new()
    {
        PenWidth = _penWidth,
        PenOpacity = _penOpacity,
        PenColor = _penColor,
        HighlighterWidth = _hlWidth,
        HighlighterOpacity = _hlOpacity,
        HighlighterColor = _hlColor,
        BlurKind = _blurKind,
        GaussianStrength = _gaussianStrength,
        MosaicStrength = _mosaicStrength,
        TextFont = _textFont,
        TextSize = _textSize,
        TextColor = _textColor,
        TextBold = _textBold,
        TextItalic = _textItalic,
        TextStrikethrough = _textStrike,
        ShapeKind = _shapeKind,
        ShapeFilled = _shapeFilled,
        ShapeColor = _shapeColor,
        ShapeWidth = _shapeWidth,
        LineWidth = _lineWidth,
        LineColor = _lineColor,
        LineArrowStart = _lineArrowStart,
        LineArrowEnd = _lineArrowEnd,
        NumberSize = _numberSize,
        EraserWidth = _eraserWidth,
        MagnifyShape = _magnifyShape,
        MagnifyZoom = _magnifyZoom,
        MagnifyBorderWidth = _magnifyBorderWidth,
        MagnifyBorderColor = _magnifyBorderColor,
        MagnifyConnector = _magnifyConnector,
        MagnifyShadow = _magnifyShadow,
        MagnifySmooth = _magnifySmooth,
        MagnifyIncludeAnnotations = _magnifyWithAnnotations,
    };

    /// <summary>As the overlay closes: save what this capture changed, and only that, so it
    /// never puts back defaults the Settings window set meanwhile (<see cref="ToolDefaults.Merge"/>).</summary>
    private void PersistSettings()
    {
        var now = CurrentDefaults();
        var colors = _customColors.Select(ToHex).ToList();
        if (now == _startDefaults && colors.SequenceEqual(_settings.CustomColors)) return;

        ToolDefaults.Merge(_startDefaults, now, ToolDefaults.From(_settings)).WriteTo(_settings);
        _settings.CustomColors = colors;
        _settings.Save();
    }
}
