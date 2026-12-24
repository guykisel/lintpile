using System;
using System.Collections.Generic;

public class BuildToolExample {
    public void Run(Dictionary<string, int> map) {
        try {
            DoWork();
        // ruleid: smells/csharp-empty-catch
        } catch (Exception) {}

        try {
            DoWork();
        // ok: smells/csharp-empty-catch
        } catch (Exception ex) {
            Console.Error.WriteLine(ex);
        }

        // ruleid: smells/csharp-lbyl-contains-key
        if (map.ContainsKey("fps")) {
            Console.WriteLine(map["fps"]);
        }

        // ok: smells/csharp-lbyl-contains-key
        if (map.ContainsKey("fps")) {
            Console.WriteLine(map["resolution"]);
        }

        // ok: smells/csharp-lbyl-contains-key
        if (map.TryGetValue("fps", out var fps)) {
            Console.WriteLine(fps);
        }
    }

    public void Unfinished() {
        // ruleid: smells/csharp-not-implemented
        throw new NotImplementedException("fill in later");
    }

    // ok: smells/csharp-not-implemented
    private void DoWork() {}

    public void TestTautology(int actual) {
        // ruleid: smells/csharp-tautological-assert
        Assert.Equal(actual, actual);
        // ok: smells/csharp-tautological-assert
        Assert.Equal(42, actual);
        // ruleid: smells/csharp-tautological-assert
        Assert.True(true);
        // ruleid: smells/csharp-tautological-assert
        Assert.AreEqual(actual, actual);
    }
}
