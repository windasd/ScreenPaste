using System.Windows;
using System.Windows.Automation;
using System.Windows.Controls;
using ScreenPaste.Editor;
using ScreenPaste.Settings;
using Xunit;

namespace ScreenPaste.Tests;

/// <summary>
/// The Settings window's tool defaults dialog, driven without showing it: it shows the values
/// the next capture starts with, writes back only what was changed in it (a capture that closed
/// meanwhile keeps the rest), and can put back the factory defaults. WPF controls need an STA
/// thread, hence <see cref="StaRunner"/>.
/// </summary>
public sealed class ToolDefaultsWindowTests
{
    /// <summary>The control for <paramref name="id"/> (a <see cref="ToolDefaults"/> property name).</summary>
    private static T Control<T>(DependencyObject root, string id) where T : DependencyObject =>
        Find<T>(root, id) ?? throw new InvalidOperationException("no control " + id);

    private static T? Find<T>(DependencyObject node, string id) where T : DependencyObject
    {
        if (node is T match && AutomationProperties.GetAutomationId(node) == id) return match;
        foreach (var child in LogicalTreeHelper.GetChildren(node).OfType<DependencyObject>())
            if (Find<T>(child, id) is { } found) return found;
        return null;
    }

    private static object? Selected(ComboBox combo) => ((ComboBoxItem)combo.SelectedItem).Tag;

    [Fact]
    public void TheDialog_ShowsTheValuesTheNextCaptureStartsWith()
    {
        StaRunner.Run(() =>
        {
            var window = new ToolDefaultsWindow(new AppSettings
            {
                PenWidth = 9, MagnifyZoom = 4, ShapeKind = "Ellipse", ShapeFilled = true, MagnifyShadow = false,
            });

            Assert.Equal(9, Control<Slider>(window, nameof(ToolDefaults.PenWidth)).Value);
            Assert.Equal(4, Control<Slider>(window, nameof(ToolDefaults.MagnifyZoom)).Value);
            Assert.Equal(ShapeKind.Ellipse, Selected(Control<ComboBox>(window, nameof(ToolDefaults.ShapeKind))));
            Assert.Equal(true, Selected(Control<ComboBox>(window, nameof(ToolDefaults.ShapeFilled))));
            Assert.False(Control<CheckBox>(window, nameof(ToolDefaults.MagnifyShadow)).IsChecked);
            window.Close();
        });
    }

    [Fact]
    public void Apply_WritesWhatWasChanged_AndKeepsWhatACaptureSavedMeanwhile()
    {
        StaRunner.Run(() =>
        {
            var settings = new AppSettings();
            var window = new ToolDefaultsWindow(settings);

            Control<Slider>(window, nameof(ToolDefaults.LineWidth)).Value = 8;
            Control<Slider>(window, nameof(ToolDefaults.MosaicStrength)).Value = 24;
            Control<CheckBox>(window, nameof(ToolDefaults.LineArrowStart)).IsChecked = true;
            Control<ComboBox>(window, nameof(ToolDefaults.BlurKind)).SelectedIndex = 1;
            settings.TextSize = 40;   // a capture closed while the dialog was open

            window.Apply();

            Assert.Equal(8, settings.LineWidth);
            Assert.Equal(24, settings.MosaicStrength);
            Assert.True(settings.LineArrowStart);
            Assert.Equal("Mosaic", settings.BlurKind);
            Assert.Equal(40, settings.TextSize);
            window.Close();
        });
    }

    [Fact]
    public void ASliderStep_LandsOnTheSlidersGrid()
    {
        StaRunner.Run(() =>
        {
            var window = new ToolDefaultsWindow(new AppSettings());

            Control<Slider>(window, nameof(ToolDefaults.TextSize)).Value = 31.3;   // the text size steps by 2
            Control<Slider>(window, nameof(ToolDefaults.PenOpacity)).Value = 47;   // percent, in steps of 5

            Assert.Equal(32, window.Values.TextSize);
            Assert.Equal(0.45, window.Values.PenOpacity, 6);
            window.Close();
        });
    }

    [Fact]
    public void ResetAll_ShowsTheFactoryDefaults()
    {
        StaRunner.Run(() =>
        {
            var window = new ToolDefaultsWindow(new AppSettings { PenWidth = 30, LineArrowEnd = false, BlurKind = "Mosaic" });

            window.ResetAll();

            Assert.Equal(ToolDefaults.From(new AppSettings()), window.Values);
            Assert.Equal(4, Control<Slider>(window, nameof(ToolDefaults.PenWidth)).Value);
            Assert.True(Control<CheckBox>(window, nameof(ToolDefaults.LineArrowEnd)).IsChecked);
            Assert.Equal(BlurKind.Gaussian, Selected(Control<ComboBox>(window, nameof(ToolDefaults.BlurKind))));
            window.Close();
        });
    }
}
