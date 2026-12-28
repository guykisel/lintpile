using System;
using System.Collections.Generic;

public class BuildToolExample {
    public void Run(Dictionary<string, int> map, Dictionary<string, int> defaults) {
        try {
            DoWork();
        // ruleid: smells/csharp-empty-catch
        } catch (Exception) {}
        // ruleid: smells/csharp-empty-catch
        try { DoWork(); } catch (Exception) { ; }
        // ruleid: smells/csharp-empty-catch
        try { DoWork(); } catch (Exception) {
            ; ;
        }
        // ok: smells/csharp-empty-catch
        try { DoWork(); } catch (Exception) { ; throw; }
        // ok: smells/csharp-empty-catch
        try { DoWork(); } catch (Exception) { /* Optional cleanup. */ ; }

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

        // ok: smells/csharp-lbyl-contains-key
        if (map.ContainsKey("fps")) {
            map["fps"] = 60;
        }

        // ok: smells/csharp-lbyl-contains-key
        if (map.ContainsKey("fps")) {
            map["fps"] += 1;
        }

        // ok: smells/csharp-lbyl-contains-key
        if (map.ContainsKey("fps")) {
            map["fps"]++;
        }

        // ok: smells/csharp-lbyl-contains-key
        if (map.ContainsKey("fps")) {
            --map["fps"];
        }

        // ruleid: smells/csharp-lbyl-contains-key
        if (map.ContainsKey("fps")) {
            defaults["fps"] = -map["fps"];
        }

        // ok: smells/csharp-lbyl-contains-key
        if (map.ContainsKey("fps")) {
            // Console.WriteLine(map["fps"]);
            Console.WriteLine("map[\"fps\"]");
            Console.WriteLine(defaults["fps"]);
        }
    }

    public void Unfinished() {
        // ruleid: smells/csharp-not-implemented
        throw new NotImplementedException("fill in later");
    }

    public void Save() {
        // ruleid: smells/csharp-not-implemented
        throw new System.NotImplementedException();
    }

    // ruleid: smells/csharp-not-implemented
    public int Load() => throw new NotImplementedException("missing save reader");

    // ruleid: smells/csharp-not-implemented
    public int Version => throw new global::System.NotImplementedException();

    // ok: smells/csharp-not-implemented
    public int Read(bool supported) => supported ? 1 : throw new NotImplementedException();

    // ok: smells/csharp-not-implemented
    public void Write() => throw new NotSupportedException();

    // ok: smells/csharp-not-implemented
    public Exception CreateError() => new NotImplementedException();

    public void Wrap() {
        // ok: smells/csharp-not-implemented
        throw new InvalidOperationException("failed", new NotImplementedException());
    }

    // ok: smells/csharp-not-implemented
    public void Custom() => throw new Game.NotImplementedException();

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
        // ruleid: smells/csharp-tautological-assert
        Assert.Equal(42, 42);
        // ok: smells/csharp-tautological-assert
        Assert.Equal(Next(), Next());
        // ok: smells/csharp-tautological-assert
        Assert.AreEqual(obj.Value, obj.Value);
        // ok: smells/csharp-tautological-assert
        Assert.AreEqual(a, b);
    }
}

class Layouts {
    void Test() {
        // ruleid: smells/csharp-tautological-assert
        Assert.AreEqual /*gap*/ (a, a);
        // ok: smells/csharp-tautological-assert
        Assert.AreEqual /*gap*/ (a, a, delta);
    }
}
