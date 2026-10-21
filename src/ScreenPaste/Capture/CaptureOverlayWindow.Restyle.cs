using System.Windows;
using System.Windows.Controls;
using System.Windows.Media;
using System.Windows.Shapes;
using ScreenPaste.Editor;
using ScreenPaste.Rendering;
using ScreenPaste.Settings;

namespace ScreenPaste.Capture;

/// <summary>
/// Editing an annotation after it was drawn, from the toolbar. Selecting one shows its tool's
/// options holding its own values (<see cref="EditingTool"/>); changing them restyles it, as
/// one undo step per slider drag, held key or run of wheel notches
/// (<see cref="EditHistory.PushOrMerge"/>), and makes them the tool's too, so what is drawn
/// next looks alike and the next capture starts with them. With nothing selected the options
/// are the tool's. Rectangles and ellipses, lines, text, blurs, number markers and magnifiers
/// are edited this way (<see cref="AnnotationStyles"/>); a rectangle made an ellipse, or back,
/// is a new shape in its place.
/// </summary>
public partial class CaptureOverlayWindow
{
    private bool _loadingControls;   // the options are being filled in, not changed by the user

    /// <summary>The tool whose options the toolbar shows: the selected annotation's, else the
    /// active tool's (a sticker has none to show).</summary>
    private ToolKind EditingTool =>
        _selected is { } el && AnnotationStyles.ToolOf(el) is { } kind && kind != ToolKind.Sticker ? kind : _tool;

    private void InitRestyle()
    {
        // A slider drag, a held key or a run of wheel notches is one undo step: it ends with the
        // button or key let go, or a new press (a slider grabbed after wheel notches).
        PreviewMouseDown += (_, _) => _history.Seal();
        PreviewMouseUp += (_, _) => _history.Seal();
        PreviewKeyUp += (_, _) => _history.Seal();
        // Undo and redo may have restyled the selected annotation, or swapped it.
        _history.Changed += () =>
        {
            if (_selected != null && !_loadingControls) RefreshOptions();
        };
    }

    /// <summary>Select <paramref name="element"/>: the box around it, and its options on the toolbar.</summary>
    private void Select(FrameworkElement element)
    {
        bool changed = _selected != element;
        _selected = element;
        UpdateSelectionBox();
        if (!changed) return;
        _history.Seal();
        RefreshOptions();
    }

    /// <summary>Show <see cref="EditingTool"/>'s options, holding the selected annotation's
    /// values or the tool's.</summary>
    private void RefreshOptions()
    {
        if (_penOptionsPanel == null) return;   // before the toolbar is built
        var tool = EditingTool;
        _penOptionsPanel.Visibility = Shown(tool is ToolKind.MarkerPen or ToolKind.Highlighter);
        _blurOptionsPanel.Visibility = Shown(tool == ToolKind.Blur);
        _textOptionsPanel.Visibility = Shown(tool == ToolKind.Text);
        _shapeOptionsPanel.Visibility = Shown(tool == ToolKind.Shape);
        _lineOptionsPanel.Visibility = Shown(tool == ToolKind.Line);
        _stickerOptionsPanel.Visibility = Shown(tool == ToolKind.Sticker);
        _magnifyOptionsPanel.Visibility = Shown(tool == ToolKind.Magnify);
        _numberOptionsPanel.Visibility = Shown(tool == ToolKind.Number);
        _eraserOptionsPanel.Visibility = Shown(tool == ToolKind.Eraser);

        switch (tool)
        {
            case ToolKind.MarkerPen or ToolKind.Highlighter: LoadPenControls(); break;
            case ToolKind.Blur: ShowBlurSpec(CurrentBlurSpec()); break;
            case ToolKind.Text: ShowTextStyle(CurrentTextStyle()); break;
            case ToolKind.Shape: ShowShapeStyle(CurrentShapeStyle()); break;
            case ToolKind.Line: ShowLineStyle(CurrentLineStyle()); break;
            case ToolKind.Magnify: ShowMagnifyStyle(CurrentMagnifyStyle()); break;
            case ToolKind.Number: ShowNumberSpec(CurrentNumberSpec()); break;
        }
        RefreshSwatchSelection();
    }

    private static Visibility Shown(bool visible) => visible ? Visibility.Visible : Visibility.Collapsed;

    /// <summary>Fill in controls without their changes counting as the user's.</summary>
    private void Loading(Action fill)
    {
        bool was = _loadingControls;
        _loadingControls = true;
        try { fill(); }
        finally { _loadingControls = was; }
    }

    /// <summary>Record a restyle of <paramref name="element"/>, joined to the one before while
    /// the same drag or key goes on.</summary>
    private void RecordRestyle(FrameworkElement element, Action undo, Action redo) =>
        _history.PushOrMerge((element, "style"), undo, redo);

    /// <summary>The colour the options show: the selected annotation's, else the tool's.</summary>
    private Color CurrentColor() => EditingTool switch
    {
        ToolKind.Text => CurrentTextStyle().Color,
        ToolKind.Shape => CurrentShapeStyle().Color,
        ToolKind.Number => CurrentNumberSpec().Fill,
        ToolKind.Line => CurrentLineStyle().Color,
        ToolKind.Magnify => CurrentMagnifyStyle().BorderColor,
        ToolKind.Highlighter => _hlColor,
        _ => _penColor,
    };

    /// <summary>A colour for <see cref="EditingTool"/>, made by <paramref name="recolor"/> from
    /// the current one (a swatch keeps the opacity, the picker sets it, the wheel steps it).
    /// False for the pens, which keep their opacity apart.</summary>
    private bool Recolor(Func<Color, Color> recolor)
    {
        switch (EditingTool)
        {
            case ToolKind.Text: ChangeText(s => s with { Color = recolor(s.Color) }); break;
            case ToolKind.Shape: ChangeShape(s => s with { Color = recolor(s.Color) }); break;
            case ToolKind.Number: ChangeNumber(s => s with { Fill = recolor(s.Fill) }); break;
            case ToolKind.Line: ChangeLine(s => s with { Color = recolor(s.Color) }); break;
            case ToolKind.Magnify: ChangeMagnify(s => s with { BorderColor = recolor(s.BorderColor) }); break;
            default: return false;
        }
        RefreshSwatchSelection();
        return true;
    }

    private static Color WithRgb(Color alphaOf, Color rgb) => Color.FromArgb(alphaOf.A, rgb.R, rgb.G, rgb.B);

    // ---------------------------------------------------------------- shapes ---

    private ShapeStyle ToolShapeStyle() => new(_shapeKind, _shapeFilled, _shapeColor, _shapeWidth);

    private ShapeStyle CurrentShapeStyle() =>
        _selected is { } el && AnnotationStyles.ShapeStyleOf(el) is { } style ? style : ToolShapeStyle();

    private void ChangeShape(Func<ShapeStyle, ShapeStyle> change)
    {
        if (_loadingControls) return;
        var next = change(CurrentShapeStyle());
        if (_selected is Shape shape && AnnotationStyles.ShapeStyleOf(shape) is { } before && next != before)
            RestyleShape(shape, before, next);
        _shapeKind = next.Kind;
        _shapeFilled = next.Filled;
        _shapeColor = next.Color;
        _shapeWidth = next.Width;
        ShowShapeStyle(next);
    }

    private void RestyleShape(Shape shape, ShapeStyle before, ShapeStyle after)
    {
        var restyled = AnnotationStyles.WithShapeStyle(shape, after);
        if (restyled != shape)
        {
            ReplaceAnnotation(shape, restyled);
            return;
        }
        RecordRestyle(shape,
            undo: () => AnnotationStyles.WithShapeStyle(shape, before),
            redo: () => AnnotationStyles.WithShapeStyle(shape, after));
    }

    private void ShowShapeStyle(ShapeStyle style) => Loading(() =>
    {
        foreach (var b in _shapeKindButtons)
            b.Background = (ShapeKind)b.Tag! == style.Kind ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        foreach (var b in _shapeStyleButtons)
            b.Background = (bool)b.Tag! == style.Filled ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _shapeWidthSlider.Value = style.Width;
        RefreshSwatchSelection();
    });

    /// <summary>Put <paramref name="now"/> where <paramref name="old"/> is, at its depth and
    /// selected in its stead, as one undo step.</summary>
    private void ReplaceAnnotation(FrameworkElement old, FrameworkElement now)
    {
        if (old.Parent is not Canvas host) return;
        void Swap(FrameworkElement from, FrameworkElement to)
        {
            int index = host.Children.IndexOf(from);
            if (index < 0) return;
            host.Children.RemoveAt(index);
            host.Children.Insert(index, to);
            if (_selected == from) _selected = to;
            host.UpdateLayout();   // the selection box reads the arranged size
        }
        Swap(old, now);
        _history.Push(undo: () => Swap(now, old), redo: () => Swap(old, now));
    }

    // ---------------------------------------------------------------- lines ---

    private LineStyle ToolLineStyle() => new(_lineColor, _lineWidth, _lineArrowStart, _lineArrowEnd);

    private LineStyle CurrentLineStyle() =>
        _selected is { } el && AnnotationStyles.LineStyleOf(el) is { } style ? style : ToolLineStyle();

    private void ChangeLine(Func<LineStyle, LineStyle> change)
    {
        if (_loadingControls) return;
        var next = change(CurrentLineStyle());
        if (_selected is Path path && AnnotationStyles.LineStyleOf(path) is { } before && next != before)
        {
            AnnotationStyles.SetLineStyle(path, next);
            RecordRestyle(path,
                undo: () => AnnotationStyles.SetLineStyle(path, before),
                redo: () => AnnotationStyles.SetLineStyle(path, next));
        }
        _lineColor = next.Color;
        _lineWidth = next.Width;
        _lineArrowStart = next.ArrowStart;
        _lineArrowEnd = next.ArrowEnd;
        ShowLineStyle(next);
        RefreshLineStrip();   // an open strip shows its new look at once
    }

    private void ShowLineStyle(LineStyle style) => Loading(() =>
    {
        _lineWidthSlider.Value = style.Width;
        _arrowStartButton.Background = style.ArrowStart ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _arrowEndButton.Background = style.ArrowEnd ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        RefreshSwatchSelection();
    });

    // ---------------------------------------------------------------- text ---

    private TextStyle ToolTextStyle() => new(_textFont, _textSize, _textColor, _textBold, _textItalic, _textStrike);

    /// <summary>The text the options edit: the one being typed, else the selected one.</summary>
    private TextBox? TextTarget => _editingText ?? _selected as TextBox;

    private TextStyle CurrentTextStyle() => TextTarget is { } box ? AnnotationStyles.TextStyleOf(box) : ToolTextStyle();

    private void ChangeText(Func<TextStyle, TextStyle> change)
    {
        if (_loadingControls) return;
        var next = change(CurrentTextStyle());
        if (_editingText is { } typing)
        {
            AnnotationStyles.SetTextStyle(typing, next);   // recorded with the text when it is done
        }
        else if (_selected is TextBox box && AnnotationStyles.TextStyleOf(box) is var before && next != before)
        {
            void Set(TextStyle style)
            {
                AnnotationStyles.SetTextStyle(box, style);
                TextHost.UpdateLayout();   // the selection box reads the new size
            }
            Set(next);
            RecordRestyle(box, undo: () => Set(before), redo: () => Set(next));
        }
        _textFont = next.Font;
        _textSize = next.Size;
        _textColor = next.Color;
        _textBold = next.Bold;
        _textItalic = next.Italic;
        _textStrike = next.Strikethrough;
        ShowTextStyle(next);
        RefocusText();
    }

    private void ShowTextStyle(TextStyle style) => Loading(() =>
    {
        _fontCombo.SelectedItem = style.Font;
        if (_fontCombo.SelectedItem == null) _fontCombo.Text = style.Font;
        _textSizeSlider.Value = style.Size;
        _boldButton.Background = style.Bold ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _italicButton.Background = style.Italic ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _strikeButton.Background = style.Strikethrough ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        RefreshSwatchSelection();
    });

    // ---------------------------------------------------------------- blur ---

    private BlurSpec CurrentBlurSpec() =>
        _selected is Canvas { Tag: BlurSpec spec } ? spec : new BlurSpec(_blurKind, BlurStrength);

    private void ChangeBlur(Func<BlurSpec, BlurSpec> change)
    {
        if (_loadingControls) return;
        var next = change(CurrentBlurSpec());
        if (_selected is Canvas { Tag: BlurSpec before } blur && next != before)
        {
            BlurEffects.SetSpec(blur, next);   // the history's Changed hook re-samples it
            RecordRestyle(blur, undo: () => BlurEffects.SetSpec(blur, before), redo: () => BlurEffects.SetSpec(blur, next));
        }
        _blurKind = next.Kind;
        BlurStrength = next.Strength;
        ShowBlurSpec(next);
    }

    /// <summary>Another blur kind, with that kind's own strength (each kind keeps one).</summary>
    private void ChangeBlurKind(BlurKind kind) => ChangeBlur(s =>
        s.Kind == kind ? s : new BlurSpec(kind, kind == BlurKind.Mosaic ? _mosaicStrength : _gaussianStrength));

    private void ShowBlurSpec(BlurSpec spec) => Loading(() =>
    {
        foreach (var b in _blurKindButtons)
            b.Background = (BlurKind)b.Tag! == spec.Kind ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _blurSlider.Value = spec.Strength;
    });

    // ---------------------------------------------------------------- number markers ---

    private NumberMarkerSpec CurrentNumberSpec() =>
        _selected is { } el && NumberMarker.SpecOf(el) is { } spec ? spec : new NumberMarkerSpec(_numbers.Next, _numberSize, _shapeColor);

    private void ChangeNumber(Func<NumberMarkerSpec, NumberMarkerSpec> change)
    {
        if (_loadingControls) return;
        var next = change(CurrentNumberSpec());
        if (_selected is { } marker && NumberMarker.SpecOf(marker) is { } before && next != before)
        {
            void Set(NumberMarkerSpec spec)
            {
                NumberMarker.SetSpec(marker, spec);
                ShapeHost.UpdateLayout();   // the selection box reads the new size
            }
            Set(next);
            RecordRestyle(marker, undo: () => Set(before), redo: () => Set(next));
        }
        _numberSize = next.Diameter;
        _shapeColor = next.Fill;   // markers are drawn in the shape colour
        ShowNumberSpec(next);
    }

    private void ShowNumberSpec(NumberMarkerSpec spec) => Loading(() =>
    {
        _numberSizeSlider.Value = spec.Diameter;
        RefreshSwatchSelection();
    });

    // ---------------------------------------------------------------- magnifiers ---

    private MagnifySpec ToolMagnifyStyle() => new(default, _magnifyShape, _magnifyZoom, _magnifyBorderWidth,
        _magnifyBorderColor, _magnifyConnector, _magnifyShadow, _magnifySmooth, _magnifyWithAnnotations);

    private MagnifySpec CurrentMagnifyStyle() =>
        _selected is { } el && MagnifyEffects.SpecOf(el) is { } spec ? spec : ToolMagnifyStyle();

    private void ChangeMagnify(Func<MagnifySpec, MagnifySpec> change)
    {
        if (_loadingControls) return;
        var next = change(CurrentMagnifyStyle());
        next = next with { Zoom = Math.Clamp(next.Zoom, MagnifyEffects.MinZoom, MagnifyEffects.MaxZoom) };
        if (_selected is { } mag && MagnifyEffects.SpecOf(mag) is { } before && next with { Source = before.Source } != before)
        {
            var viewBefore = MagnifyEffects.ViewPosition(mag);
            MagnifyEffects.Restyle(mag, next);
            MagnifyEffects.ClampViewInto(mag, RegionBounds());   // a bigger view stays on the capture
            var after = MagnifyEffects.SpecOf(mag)!;
            var viewAfter = MagnifyEffects.ViewPosition(mag);
            ResampleMagnifier(mag);
            AfterMagnifyReframe();
            RecordRestyle(mag,
                undo: () => SetMagnifier(mag, before, viewBefore),
                redo: () => SetMagnifier(mag, after, viewAfter));
        }
        _magnifyShape = next.Shape;
        _magnifyZoom = next.Zoom;
        _magnifyBorderWidth = next.BorderThickness;
        _magnifyBorderColor = next.BorderColor;
        _magnifyConnector = next.Connector;
        _magnifyShadow = next.Shadow;
        _magnifySmooth = next.Smooth;
        _magnifyWithAnnotations = next.IncludeAnnotations;
        ShowMagnifyStyle(next);
    }

    /// <summary>Put a magnifier's look, framed source and view back exactly (undo / redo).</summary>
    private void SetMagnifier(FrameworkElement mag, MagnifySpec spec, Point view)
    {
        MagnifyEffects.Restyle(mag, spec);
        MagnifyEffects.SetFrame(mag, spec.Source, view);
        AfterMagnifyReframe();
    }

    private void ShowMagnifyStyle(MagnifySpec spec) => Loading(() =>
    {
        foreach (var b in _magnifyShapeButtons)
            b.Background = (ShapeKind)b.Tag! == spec.Shape ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _magnifyZoomSlider.Value = spec.Zoom;
        _magnifyBorderSlider.Value = spec.BorderThickness;
        _magnifyConnectorButton.Background = spec.Connector ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _magnifyShadowButton.Background = spec.Shadow ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _magnifySmoothButton.Background = spec.Smooth ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        _magnifyAnnotationsButton.Background = spec.IncludeAnnotations ? Theme.ActiveBrush : Theme.ButtonBgBrush;
        RefreshSwatchSelection();
    });
}
