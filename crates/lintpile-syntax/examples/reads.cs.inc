using System;
using System.Collections.Generic;

// Synthetic recording API: the assertion returns its result so all reads run.
public static class Reads {
    static class Assert {
        public static bool Equal(string a, string b) => a == b;
    }
    static int count;
    static string Key => ++count % 2 == 1 ? "oak" : "elm";
    public struct Symbol {
        public static implicit operator string(Symbol value) => Key;
    }
    static string Wrap(string value) => value;
    static string Record(bool assertion, bool comparison, int value) =>
        $"{assertion}/{comparison}/{value}/{count}";
    static string Parameter(Dictionary<string,int> d, string Key) {
        var a = Assert.Equal(Key, Key);
        var b = StringComparer.Ordinal.Equals(Key, Key);
        if (d.ContainsKey(Key)) { return Record(a, b, d[Key]); }
        throw new Exception();
    }
    static string Getter(Dictionary<string,int> d) {
        var a = Assert.Equal(Key, Key);
        var b = StringComparer.Ordinal.Equals(Key, Key);
        if (d.ContainsKey(Key)) { return Record(a, b, d[Key]); }
        throw new Exception();
    }
    static string Local(Dictionary<string,int> d) {
        string Key = "oak";
        var a = Assert.Equal(Key, Key);
        var b = StringComparer.Ordinal.Equals(Key, Key);
        if (d.ContainsKey(Key)) { return Record(a, b, d[Key]); }
        throw new Exception();
    }
    static string Converted(Dictionary<string,int> d, Symbol Key) {
        var a = Assert.Equal(Key, Key);
        var b = StringComparer.Ordinal.Equals(Key, Key);
        if (d.ContainsKey(Key)) { return Record(a, b, d[Key]); }
        throw new Exception();
    }
    static string Changed(Dictionary<string,int> d, string Key) {
        var a = Assert.Equal(Key, Key);
        var b = StringComparer.Ordinal.Equals(Key, Key);
        if (d.ContainsKey(Key)) { Key = "elm"; return Record(a, b, d[Key]); }
        throw new Exception();
    }
    static string Receiver(Dictionary<string,int> d, string Key, Dictionary<string,int> other) {
        var a = Assert.Equal(Key, Key);
        var b = StringComparer.Ordinal.Equals(Key, Key);
        if (d.ContainsKey(Key)) { d = other; return Record(a, b, d[Key]); }
        throw new Exception();
    }
    static string Consume(Dictionary<string,int> d, Queue<string> q) {
        var a = Assert.Equal(q.Dequeue(), q.Dequeue());
        var b = StringComparer.Ordinal.Equals(q.Dequeue(), q.Dequeue());
        if (d.ContainsKey(q.Dequeue())) { return Record(a, b, d[q.Dequeue()]); }
        throw new Exception();
    }
    static string Nested(Dictionary<string,int> d, Queue<string> q) {
        var a = Assert.Equal(Wrap(q.Dequeue()), Wrap(q.Dequeue()));
        var b = StringComparer.Ordinal.Equals(Wrap(q.Dequeue()), Wrap(q.Dequeue()));
        if (d.ContainsKey(Wrap(q.Dequeue()))) { return Record(a, b, d[Wrap(q.Dequeue())]); }
        throw new Exception();
    }
    static string Constant(Dictionary<string,int> d) {
        var a = Assert.Equal("oak", "oak");
        var b = StringComparer.Ordinal.Equals("oak", "oak");
        if (d.ContainsKey("oak")) { return Record(a, b, d["oak"]); }
        throw new Exception();
    }
    public static string[] Run() {
        var d = new Dictionary<string,int> { { "oak", 11 }, { "elm", 22 } };
        var other = new Dictionary<string,int> { { "oak", 33 } };
        var keys = new[] { "oak", "elm", "oak", "elm", "oak", "elm" };
        count = 0;
        var property = Getter(d);
        count = 0;
        var converted = Converted(d, new Symbol());
        count = 0;
        return new[] { Parameter(d, "oak"), property, Local(d), converted,
            Changed(d, "oak"), Receiver(d, "oak", other), Consume(d, new Queue<string>(keys)),
            Nested(d, new Queue<string>(keys)), Constant(d) };
    }
}
