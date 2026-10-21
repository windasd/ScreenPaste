using System.Windows;
using System.Windows.Controls;
using System.Windows.Controls.Primitives;
using System.Windows.Input;
using ScreenPaste.Editor;

namespace ScreenPaste.Capture;

/// <summary>
/// Editing a text annotation again. A double-click on it reopens its box with the text tool,
/// its words and look as they were, so they can be typed over and restyled from the toolbar.
/// Finishing it (Enter, Esc, a click outside, another tool) is one undo step that brings back
/// the words and look it had; emptying it removes it, which undo also brings back.
/// </summary>
public partial class CaptureOverlayWindow
{
    private (TextBox Box, string Text, TextStyle Style)? _reopenedText;   // as it was before

    /// <summary>Make the committed <paramref name="box"/> the text being typed again.</summary>
    private void ReopenText(TextBox box)
    {
        Deselect();
        SelectTool(ToolKind.Text);   // finishes any other text first
        _reopenedText = (box, box.Text, AnnotationStyles.TextStyleOf(box));
        _editingText = box;

        box.IsReadOnly = false;
        box.IsHitTestVisible = true;
        box.Focusable = true;
        box.BorderThickness = new Thickness(1);
        box.ClearValue(TextBoxBase.CaretBrushProperty);
        // As a new box has them: a copy of a text (Ctrl+Shift+V, Ctrl+drag) was made without.
        InputMethod.SetIsInputMethodEnabled(box, true);
        box.PreviewMouseDown -= TextBox_PreviewMiddleDown;
        box.PreviewMouseDown += TextBox_PreviewMiddleDown;
        InteractionLayer.IsHitTestVisible = false;   // the box takes the clicks, as a new one does
        RefreshOptions();                            // the text options, holding its look

        box.Focus();
        Keyboard.Focus(box);
        box.CaretIndex = box.Text.Length;
    }

    /// <summary>The text just finished was reopened: record what changed as one undo step
    /// (its removal, when it was emptied, at <paramref name="removedAt"/>). False for a new text.</summary>
    private bool RecordReopenedText(TextBox box, int? removedAt)
    {
        if (_reopenedText is not { } before || before.Box != box) return false;
        _reopenedText = null;

        void Show(string text, TextStyle style)
        {
            box.Text = text;
            AnnotationStyles.SetTextStyle(box, style);
            TextHost.UpdateLayout();   // the selection box reads its size
        }

        if (removedAt is { } index)
        {
            _history.Push(
                undo: () =>
                {
                    BakeText(box);   // it left the capture while being typed
                    Show(before.Text, before.Style);
                    if (!TextHost.Children.Contains(box)) TextHost.Children.Insert(Math.Clamp(index, 0, TextHost.Children.Count), box);
                },
                redo: () => TextHost.Children.Remove(box));
            return true;
        }

        var afterText = box.Text;
        var afterStyle = AnnotationStyles.TextStyleOf(box);
        if (afterText == before.Text && afterStyle == before.Style) return true;   // looked at, not changed
        _history.Push(
            undo: () => Show(before.Text, before.Style),
            redo: () => Show(afterText, afterStyle));
        return true;
    }
}
