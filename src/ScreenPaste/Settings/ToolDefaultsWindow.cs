using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using System.Windows.Media;
using ScreenPaste.Editor;
using ScreenPaste.Rendering;

namespace ScreenPaste.Settings;

/// <summary>
/// The capture tools' defaults (<see cref="ToolDefaults"/>), a group per tool: the sizes, widths,
/// colours, kinds and the magnifier's zoom each capture starts with. They are the values the
/// capture toolbar remembers, so what was last used while capturing shows here. Saving writes
/// only what was changed here (<see cref="ToolDefaults.Merge"/>), so a capture that closed
/// meanwhile keeps the rest. Each control's automation id is its property's name.
/// </summary>
internal sealed class ToolDefaultsWindow : Window
{
    private const double SliderWidth = 220;

    private readonly AppSettings _settings;
    private readonly ToolDefaults _start;
    private readonly StackPanel _list = new() { Margin = new Thickness(16, 0, 16, 8) };
    private readonly List<Action<ToolDefaults>> _shows = new();   // each control showing its value
    private bool _showing;

    /// <summary>The values as the dialog holds them now.</summary>
    internal ToolDefaults Values { get; private set; }

    public ToolDefaultsWindow(AppSettings settings)
    {
        _settings = settings;
        _start = Values = ToolDefaults.From(settings);

        Title = Loc.T("tooldef.title");
        Width = 560;
        Height = 720;
        MinWidth = 480;
        MinHeight = 400;
        WindowStartupLocation = WindowStartupLocation.CenterOwner;
        ResizeMode = ResizeMode.CanResizeWithGrip;
        Background = Theme.WindowBrush;
        Foreground = Theme.ForegroundBrush;

        AddPens();
        AddText();
        AddShapeAndLine();
        AddBlur();
        AddMagnifier();
        AddNumberAndEraser();

        var root = new DockPanel { Margin = new Thickness(0, 12, 0, 12) };
        var top = SettingsWindow.Hint(Loc.T("set.annotationHint"));
        top.Margin = new Thickness(16, 0, 16, 8);
        DockPanel.SetDock(top, Dock.Top);
        root.Children.Add(top);
        var bottom = Footer();
        DockPanel.SetDock(bottom, Dock.Bottom);
        root.Children.Add(bottom);
        root.Children.Add(new ScrollViewer
        {
            Content = _list,
            VerticalScrollBarVisibility = ScrollBarVisibility.Auto,
            HorizontalScrollBarVisibility = ScrollBarVisibility.Disabled,
        });
        Content = root;

        Show(Values);
    }

    /// <summary>Write what was changed here into the settings (not to disk).</summary>
    internal void Apply() => ToolDefaults.Merge(_start, Values, ToolDefaults.From(_settings)).WriteTo(_settings);

    /// <summary>Every tool back to the values a new install starts with.</summary>
    internal void ResetAll() => Change(ToolDefaults.From(new AppSettings()));

    private void Save()
    {
        Apply();
        _settings.Save();
        Close();
    }

    // ---------------------------------------------------------------- groups ---

    private void AddPens()
    {
        Group("tool.marker");
        SizeSlider("lbl.width", nameof(ToolDefaults.PenWidth), ToolKind.MarkerPen, d => d.PenWidth, (d, v) => d with { PenWidth = v });
        OpacitySlider(nameof(ToolDefaults.PenOpacity), d => d.PenOpacity, (d, v) => d with { PenOpacity = v });
        ColorRow(nameof(ToolDefaults.PenColor), d => (d.PenColor, d.PenOpacity),
            (d, rgb, opacity) => d with { PenColor = Opaque(rgb), PenOpacity = PenOpacity(opacity) });

        Group("tool.highlighter");
        SizeSlider("lbl.width", nameof(ToolDefaults.HighlighterWidth), ToolKind.Highlighter, d => d.HighlighterWidth, (d, v) => d with { HighlighterWidth = v });
        OpacitySlider(nameof(ToolDefaults.HighlighterOpacity), d => d.HighlighterOpacity, (d, v) => d with { HighlighterOpacity = v });
        ColorRow(nameof(ToolDefaults.HighlighterColor), d => (d.HighlighterColor, d.HighlighterOpacity),
            (d, rgb, opacity) => d with { HighlighterColor = Opaque(rgb), HighlighterOpacity = PenOpacity(opacity) });
    }

    private void AddText()
    {
        Group("tool.text");
        FontRow();
        SizeSlider("lbl.size", nameof(ToolDefaults.TextSize), ToolKind.Text, d => d.TextSize, (d, v) => d with { TextSize = v });
        Checks("lbl.style",
            ("style.bold", nameof(ToolDefaults.TextBold), d => d.TextBold, (d, v) => d with { TextBold = v }),
            ("style.italic", nameof(ToolDefaults.TextItalic), d => d.TextItalic, (d, v) => d with { TextItalic = v }),
            ("style.strike", nameof(ToolDefaults.TextStrikethrough), d => d.TextStrikethrough, (d, v) => d with { TextStrikethrough = v }));
        AlphaColorRow(nameof(ToolDefaults.TextColor), d => d.TextColor, (d, c) => d with { TextColor = c });
    }

    private void AddShapeAndLine()
    {
        Group("tool.shape");
        Choice("lbl.shape", nameof(ToolDefaults.ShapeKind), ShapeKinds, d => d.ShapeKind, (d, v) => d with { ShapeKind = v });
        Choice("lbl.style", nameof(ToolDefaults.ShapeFilled), new[] { (false, "style.outline"), (true, "style.fill") },
            d => d.ShapeFilled, (d, v) => d with { ShapeFilled = v });
        SizeSlider("lbl.lineWidth", nameof(ToolDefaults.ShapeWidth), ToolKind.Shape, d => d.ShapeWidth, (d, v) => d with { ShapeWidth = v });
        AlphaColorRow(nameof(ToolDefaults.ShapeColor), d => d.ShapeColor, (d, c) => d with { ShapeColor = c });
        Note("tooldef.numberColor");

        Group("tool.line");
        SizeSlider("lbl.lineWidth", nameof(ToolDefaults.LineWidth), ToolKind.Line, d => d.LineWidth, (d, v) => d with { LineWidth = v });
        Checks("lbl.arrows",
            ("line.arrowStart", nameof(ToolDefaults.LineArrowStart), d => d.LineArrowStart, (d, v) => d with { LineArrowStart = v }),
            ("line.arrowEnd", nameof(ToolDefaults.LineArrowEnd), d => d.LineArrowEnd, (d, v) => d with { LineArrowEnd = v }));
        AlphaColorRow(nameof(ToolDefaults.LineColor), d => d.LineColor, (d, c) => d with { LineColor = c });
    }

    private void AddBlur()
    {
        Group("tool.blur");
        Choice("lbl.type", nameof(ToolDefaults.BlurKind), new[] { (BlurKind.Gaussian, "lbl.gaussian"), (BlurKind.Mosaic, "lbl.mosaic") },
            d => d.BlurKind, (d, v) => d with { BlurKind = v });
        SizeSlider("tooldef.gaussian", nameof(ToolDefaults.GaussianStrength), ToolKind.Blur, d => d.GaussianStrength, (d, v) => d with { GaussianStrength = v });
        SizeSlider("tooldef.mosaic", nameof(ToolDefaults.MosaicStrength), ToolKind.Blur, d => d.MosaicStrength, (d, v) => d with { MosaicStrength = v });
    }

    private void AddMagnifier()
    {
        Group("tool.magnify");
        Choice("lbl.shape", nameof(ToolDefaults.MagnifyShape), ShapeKinds, d => d.MagnifyShape, (d, v) => d with { MagnifyShape = v });
        Slider("lbl.zoom", nameof(ToolDefaults.MagnifyZoom), new PenSizeRange(MagnifyEffects.MinZoom, MagnifyEffects.MaxZoom, 0.1),
            v => $"{v:0.0}×", d => d.MagnifyZoom, (d, v) => d with { MagnifyZoom = v });
        SizeSlider("lbl.border", nameof(ToolDefaults.MagnifyBorderWidth), ToolKind.Magnify, d => d.MagnifyBorderWidth, (d, v) => d with { MagnifyBorderWidth = v });
        AlphaColorRow(nameof(ToolDefaults.MagnifyBorderColor), d => d.MagnifyBorderColor, (d, c) => d with { MagnifyBorderColor = c });
        Checks("",
            ("magnify.connector", nameof(ToolDefaults.MagnifyConnector), d => d.MagnifyConnector, (d, v) => d with { MagnifyConnector = v }),
            ("magnify.shadow", nameof(ToolDefaults.MagnifyShadow), d => d.MagnifyShadow, (d, v) => d with { MagnifyShadow = v }),
            ("magnify.smooth", nameof(ToolDefaults.MagnifySmooth), d => d.MagnifySmooth, (d, v) => d with { MagnifySmooth = v }),
            ("magnify.withAnnotations", nameof(ToolDefaults.MagnifyIncludeAnnotations), d => d.MagnifyIncludeAnnotations, (d, v) => d with { MagnifyIncludeAnnotations = v }));
    }

    private void AddNumberAndEraser()
    {
        Group("tool.number");
        SizeSlider("lbl.size", nameof(ToolDefaults.NumberSize), ToolKind.Number, d => d.NumberSize, (d, v) => d with { NumberSize = v });

        Group("tool.eraser");
        SizeSlider("lbl.size", nameof(ToolDefaults.EraserWidth), ToolKind.Eraser, d => d.EraserWidth, (d, v) => d with { EraserWidth = v });
    }

    private static readonly (ShapeKind, string)[] ShapeKinds =
    {
        (ShapeKind.Rectangle, "shape.rect"), (ShapeKind.RoundedRectangle, "shape.rounded"), (ShapeKind.Ellipse, "shape.ellipse"),
    };

    /// <summary>The pens keep their opacity apart from their colour, within their slider's range.</summary>
    private static Color Opaque(Color c) => Color.FromRgb(c.R, c.G, c.B);

    private static double PenOpacity(double opacity) =>
        Math.Clamp(opacity, PenSizeStep.OpacityRange.Min, PenSizeStep.OpacityRange.Max);

    // ---------------------------------------------------------------- values ---

    /// <summary>A control changed a value: keep it, and let every other control catch up (a
    /// pen's colour picker also sets its opacity).</summary>
    private void Change(ToolDefaults next)
    {
        if (_showing || next == Values) return;
        Values = next;
        Show(next);
    }

    private void Show(ToolDefaults values)
    {
        _showing = true;
        try
        {
            foreach (var show in _shows) show(values);
        }
        finally { _showing = false; }
    }

    // ---------------------------------------------------------------- rows ---

    private void Group(string labelKey) => _list.Children.Add(SettingsWindow.Header(Loc.T(labelKey)));

    private void Note(string textKey) => _list.Children.Add(SettingsWindow.Hint(Loc.T(textKey)));

    private void AddRow(string labelKey, FrameworkElement control) =>
        _list.Children.Add(SettingsWindow.Row(labelKey.Length == 0 ? "" : Loc.T(labelKey), control));

    /// <summary>A width or size, within the tool's toolbar slider (<see cref="PenSizeStep.RangeOf"/>).</summary>
    private void SizeSlider(string labelKey, string id, ToolKind tool, Func<ToolDefaults, double> get,
        Func<ToolDefaults, double, ToolDefaults> set) =>
        Slider(labelKey, id, PenSizeStep.RangeOf(tool)!.Value, v => v.ToString("0"), get, set);

    /// <summary>A pen's opacity, shown in percent.</summary>
    private void OpacitySlider(string id, Func<ToolDefaults, double> get, Func<ToolDefaults, double, ToolDefaults> set)
    {
        var range = PenSizeStep.OpacityRange;
        Slider("lbl.opacity", id, new PenSizeRange(range.Min * 100, range.Max * 100, range.Step * 100),
            v => $"{v:0}%", d => get(d) * 100, (d, v) => set(d, Math.Round(v / 100, 6)));
    }

    /// <summary>A slider whose value lands on the range's step grid.</summary>
    private void Slider(string labelKey, string id, PenSizeRange range, Func<double, string> format,
        Func<ToolDefaults, double> get, Func<ToolDefaults, double, ToolDefaults> set)
    {
        var slider = new Slider
        {
            Minimum = range.Min, Maximum = range.Max, Width = SliderWidth, VerticalAlignment = VerticalAlignment.Center,
            SmallChange = range.Step, LargeChange = range.Step * 5,
        };
        AutomationProperties.SetAutomationId(slider, id);
        var readout = new TextBlock
        {
            Foreground = Theme.ForegroundBrush, MinWidth = 44, Margin = new Thickness(8, 0, 0, 0),
            VerticalAlignment = VerticalAlignment.Center,
        };
        slider.ValueChanged += (_, e) =>
        {
            double v = Math.Clamp(Math.Round(Math.Round(e.NewValue / range.Step) * range.Step, 6), range.Min, range.Max);
            readout.Text = format(v);
            Change(set(Values, v));
        };
        _shows.Add(d =>
        {
            slider.Value = get(d);
            readout.Text = format(get(d));
        });

        var panel = new StackPanel { Orientation = Orientation.Horizontal };
        panel.Children.Add(slider);
        panel.Children.Add(readout);
        AddRow(labelKey, panel);
    }

    /// <summary>A colour whose alpha is its opacity (text, shapes, lines, the magnifier's border).</summary>
    private void AlphaColorRow(string id, Func<ToolDefaults, Color> get, Func<ToolDefaults, Color, ToolDefaults> set) =>
        ColorRow(id, d => (get(d), get(d).A / 255.0),
            (d, rgb, opacity) => set(d, Color.FromArgb((byte)Math.Round(opacity * 255), rgb.R, rgb.G, rgb.B)));

    /// <summary>A swatch that opens the capture's colour picker (colour and opacity).</summary>
    private void ColorRow(string id, Func<ToolDefaults, (Color Rgb, double Opacity)> get,
        Func<ToolDefaults, Color, double, ToolDefaults> set)
    {
        var swatch = new Button
        {
            Width = 64, Height = 22, HorizontalAlignment = HorizontalAlignment.Left,
            BorderBrush = Theme.ControlBorderBrush, BorderThickness = new Thickness(1),
            ToolTip = Loc.T("color.more"),
        };
        AutomationProperties.SetAutomationId(swatch, id);
        _shows.Add(d =>
        {
            var (rgb, opacity) = get(d);
            swatch.Background = Theme.SwatchBrush(Color.FromArgb((byte)Math.Round(opacity * 255), rgb.R, rgb.G, rgb.B));
        });
        swatch.Click += (_, _) =>
        {
            var (rgb, opacity) = get(Values);
            var dlg = new ColorPickerWindow(rgb, opacity, ScreenRectOf(swatch)) { Owner = this };
            if (dlg.ShowDialog() == true) Change(set(Values, dlg.SelectedColor, dlg.SelectedOpacity));
        };
        AddRow("lbl.color", swatch);
    }

    /// <summary>One value of a few (a shape kind, outline or fill, a blur kind).</summary>
    private void Choice<T>(string labelKey, string id, IEnumerable<(T Value, string TextKey)> items,
        Func<ToolDefaults, T> get, Func<ToolDefaults, T, ToolDefaults> set) where T : notnull
    {
        var combo = ThemedCombo(id);
        foreach (var (value, textKey) in items)
            combo.Items.Add(new ComboBoxItem { Content = ComboText(Loc.T(textKey)), Tag = value });
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is ComboBoxItem { Tag: T value }) Change(set(Values, value));
        };
        _shows.Add(d => combo.SelectedItem = combo.Items.Cast<ComboBoxItem>().First(i => Equals(i.Tag, get(d))));
        AddRow(labelKey, combo);
    }

    /// <summary>A few on/off options side by side.</summary>
    private void Checks(string labelKey,
        params (string TextKey, string Id, Func<ToolDefaults, bool> Get, Func<ToolDefaults, bool, ToolDefaults> Set)[] checks)
    {
        var panel = new WrapPanel();
        foreach (var (textKey, id, get, set) in checks)
        {
            var box = new CheckBox
            {
                Content = Loc.T(textKey), Foreground = Theme.ForegroundBrush,
                VerticalAlignment = VerticalAlignment.Center, Margin = new Thickness(0, 2, 14, 2),
            };
            AutomationProperties.SetAutomationId(box, id);
            box.Checked += (_, _) => Change(set(Values, true));
            box.Unchecked += (_, _) => Change(set(Values, false));
            _shows.Add(d => box.IsChecked = get(d));
            panel.Children.Add(box);
        }
        AddRow(labelKey, panel);
    }

    /// <summary>The text tool's font: the installed ones, and the saved one if it is not installed.</summary>
    private void FontRow()
    {
        var combo = ThemedCombo(nameof(ToolDefaults.TextFont));
        var fonts = Fonts.SystemFontFamilies.Select(f => f.Source).OrderBy(s => s, StringComparer.OrdinalIgnoreCase);
        foreach (var font in fonts) combo.Items.Add(new ComboBoxItem { Content = ComboText(font), Tag = font });
        combo.SelectionChanged += (_, _) =>
        {
            if (combo.SelectedItem is ComboBoxItem { Tag: string font }) Change(Values with { TextFont = font });
        };
        _shows.Add(d =>
        {
            var item = combo.Items.Cast<ComboBoxItem>()
                .FirstOrDefault(i => string.Equals((string)i.Tag, d.TextFont, StringComparison.OrdinalIgnoreCase));
            if (item == null)
            {
                item = new ComboBoxItem { Content = ComboText(d.TextFont), Tag = d.TextFont };
                combo.Items.Insert(0, item);
            }
            combo.SelectedItem = item;
        });
        AddRow("lbl.font", combo);
    }

    private static ComboBox ThemedCombo(string id)
    {
        var combo = new ComboBox
        {
            VerticalAlignment = VerticalAlignment.Center, HorizontalAlignment = HorizontalAlignment.Left, MinWidth = 180,
            Background = Theme.ControlBgBrush, Foreground = Theme.ForegroundBrush, BorderBrush = Theme.ControlBorderBrush,
        };
        AutomationProperties.SetAutomationId(combo, id);
        return combo;
    }

    private static TextBlock ComboText(string text) =>
        new() { Text = text, Foreground = Theme.ForegroundBrush, VerticalAlignment = VerticalAlignment.Center };

    /// <summary>Where <paramref name="element"/> is on the screen, in physical pixels (the picker's anchor).</summary>
    private static Rect ScreenRectOf(FrameworkElement element) =>
        new(element.PointToScreen(new Point(0, 0)), element.PointToScreen(new Point(element.ActualWidth, element.ActualHeight)));

    private FrameworkElement Footer()
    {
        var panel = new DockPanel { Margin = new Thickness(16, 8, 16, 0) };
        var resetAll = SettingsWindow.TextButton(Loc.T("tooldef.resetAll"), ResetAll);
        resetAll.Margin = new Thickness(0);
        DockPanel.SetDock(resetAll, Dock.Left);
        panel.Children.Add(resetAll);

        var buttons = new StackPanel { Orientation = Orientation.Horizontal, HorizontalAlignment = HorizontalAlignment.Right };
        buttons.Children.Add(SettingsWindow.TextButton(Loc.T("common.save"), Save, isDefault: true));
        var cancel = SettingsWindow.TextButton(Loc.T("common.cancel"), Close);
        cancel.IsCancel = true;
        buttons.Children.Add(cancel);
        panel.Children.Add(buttons);
        return panel;
    }
}
