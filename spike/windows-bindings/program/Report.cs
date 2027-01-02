namespace Bindings;

/// What the program prints: a line for each check, and notes under it.
sealed class Report {
    /// What every wait ends at: a hang is a FAIL.
    public static readonly TimeSpan Hang = TimeSpan.FromSeconds(30);

    public int Failed { get; private set; }
    public int Passed { get; private set; }

    readonly List<string> notes = [];

    /// Printed under the check's line, or the names'.
    public void Note(string text) => notes.Add(text);

    public void PrintNotes() {
        foreach (var note in notes) Console.WriteLine($"     {note}");
        notes.Clear();
    }

    public async Task Check(string name, Func<Task> body) {
        try {
            await Task.Run(body).WaitAsync(TimeSpan.FromSeconds(120));
            Passed++;
            Console.WriteLine($"PASS {name}");
        } catch (Exception error) {
            Failed++;
            Console.WriteLine($"FAIL {name}: {error.GetType().FullName}: {error.Message}");
            Note(error.ToString());
        }
        PrintNotes();
    }

    public static void That(bool holds, string what) {
        if (!holds) throw new Exception($"not so: {what}");
    }

    public static void Same<T>(T expected, T found, string what) {
        if (!EqualityComparer<T>.Default.Equals(expected, found)) {
            throw new Exception($"{what}: expected {expected}, found {found}");
        }
    }

    /// The exception of type E that `call` throws.
    public static E Throws<E>(Action call) where E : Exception {
        try {
            call();
        } catch (E error) {
            return error;
        }
        throw new Exception($"no {typeof(E).FullName} was thrown");
    }

    public static async Task<E> Throws<E>(Func<Task> call) where E : Exception {
        try {
            await call().WaitAsync(Hang);
        } catch (E error) {
            return error;
        }
        throw new Exception($"no {typeof(E).FullName} was thrown");
    }

    /// Looks at what nothing announces until it holds.
    public static async Task Until(Func<bool> holds, string what) {
        var deadline = DateTime.UtcNow + Hang;
        while (!holds()) {
            if (DateTime.UtcNow > deadline) throw new TimeoutException(what);
            await Task.Delay(10);
        }
    }
}
