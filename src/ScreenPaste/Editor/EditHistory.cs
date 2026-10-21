namespace ScreenPaste.Editor;

/// <summary>A minimal undo/redo stack of reversible edit commands. Changes recorded with
/// <see cref="PushOrMerge"/> under one key, one after another, are one undo step: a slider
/// dragged over a selected annotation changes it many times.</summary>
public sealed class EditHistory
{
    public readonly record struct Command(Action Undo, Action Redo);

    private readonly Stack<Command> _undo = new();
    private readonly Stack<Command> _redo = new();
    private object? _mergeKey;   // the key the top command may still take changes of

    public event Action? Changed;

    public bool CanUndo => _undo.Count > 0;
    public bool CanRedo => _redo.Count > 0;

    /// <summary>Record an already-applied command.</summary>
    public void Push(Action undo, Action redo)
    {
        _mergeKey = null;
        _undo.Push(new Command(undo, redo));
        _redo.Clear();
        Changed?.Invoke();
    }

    /// <summary>Record an already-applied change of <paramref name="key"/>. Right after another
    /// change of the same key, and before <see cref="Seal"/>, it joins that one: undoing goes
    /// back to before the first, redoing on to after the last.</summary>
    public void PushOrMerge(object key, Action undo, Action redo)
    {
        if (_mergeKey != null && _mergeKey.Equals(key) && _undo.TryPop(out var top))
        {
            _undo.Push(new Command(top.Undo, redo));
            _redo.Clear();
            Changed?.Invoke();
            return;
        }
        Push(undo, redo);
        _mergeKey = key;
    }

    /// <summary>The changes so far are one step; the next one starts another (a drag ended).</summary>
    public void Seal() => _mergeKey = null;

    /// <summary>Drop all history (used when returning to the selection step).</summary>
    public void Clear()
    {
        _mergeKey = null;
        _undo.Clear();
        _redo.Clear();
        Changed?.Invoke();
    }

    public void Undo()
    {
        _mergeKey = null;
        if (_undo.Count == 0) return;
        var cmd = _undo.Pop();
        cmd.Undo();
        _redo.Push(cmd);
        Changed?.Invoke();
    }

    public void Redo()
    {
        _mergeKey = null;
        if (_redo.Count == 0) return;
        var cmd = _redo.Pop();
        cmd.Redo();
        _undo.Push(cmd);
        Changed?.Invoke();
    }
}
