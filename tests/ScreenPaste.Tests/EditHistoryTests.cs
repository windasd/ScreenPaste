using ScreenPaste.Editor;
using Xunit;

namespace ScreenPaste.Tests;

/// <summary>
/// The capture's undo stack. A slider dragged over a selected annotation changes it many times;
/// <see cref="EditHistory.PushOrMerge"/> keeps those as one undo step, until the drag ends
/// (<see cref="EditHistory.Seal"/>) or anything else is recorded.
/// </summary>
public sealed class EditHistoryTests
{
    /// <summary>A value the commands set.</summary>
    private sealed class Value
    {
        public int Now;
        public Action Set(int v) => () => Now = v;
    }

    [Fact]
    public void PushOrMerge_JoinsChangesOfOneKey_IntoOneUndoStep()
    {
        var history = new EditHistory();
        var value = new Value();

        foreach (int v in new[] { 1, 2, 3 })
        {
            int before = value.Now;
            value.Now = v;
            history.PushOrMerge("width", undo: value.Set(before), redo: value.Set(v));
        }
        history.Undo();

        Assert.Equal(0, value.Now);       // back to before the first change
        Assert.False(history.CanUndo);
        history.Redo();
        Assert.Equal(3, value.Now);       // to after the last
    }

    [Fact]
    public void Seal_StartsANewUndoStep()
    {
        var history = new EditHistory();
        var value = new Value();

        value.Now = 1;
        history.PushOrMerge("width", value.Set(0), value.Set(1));
        history.Seal();
        value.Now = 2;
        history.PushOrMerge("width", value.Set(1), value.Set(2));
        history.Undo();

        Assert.Equal(1, value.Now);
        Assert.True(history.CanUndo);
    }

    [Fact]
    public void AnotherKey_OrAnotherCommand_StartsANewUndoStep()
    {
        var history = new EditHistory();
        var value = new Value();

        value.Now = 1;
        history.PushOrMerge("width", value.Set(0), value.Set(1));
        value.Now = 2;
        history.PushOrMerge("colour", value.Set(1), value.Set(2));
        history.Push(() => { }, () => { });
        value.Now = 3;
        history.PushOrMerge("colour", value.Set(2), value.Set(3));

        history.Undo();
        Assert.Equal(2, value.Now);
        history.Undo();   // the plain command
        history.Undo();
        Assert.Equal(1, value.Now);
    }

    [Fact]
    public void AnUndo_EndsTheMerge()
    {
        var history = new EditHistory();
        var value = new Value();

        value.Now = 1;
        history.PushOrMerge("width", value.Set(0), value.Set(1));
        history.Undo();
        history.Redo();
        value.Now = 2;
        history.PushOrMerge("width", value.Set(1), value.Set(2));
        history.Undo();

        Assert.Equal(1, value.Now);
    }
}
