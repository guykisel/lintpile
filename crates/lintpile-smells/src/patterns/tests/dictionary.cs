using System;
using System.Collections.Generic;

class ScoreLookup {
    void Lookup(Dictionary<string, int> scores, string key, Queue<string> keys,
                Queue<Dictionary<string, int>> tables, string[] slots,
                Dictionary<string, int>[] levels, Stack<int> indices) {
        // ruleid: smells/csharp-lbyl-contains-key
        if (scores.ContainsKey(key.Trim())) {
            Console.WriteLine(scores[key.Trim()]);
        }

        // ok: smells/csharp-lbyl-contains-key
        if (scores.ContainsKey(keys.Dequeue())) {
            Console.WriteLine(scores[keys.Dequeue()]);
        }

        // ok: smells/csharp-lbyl-contains-key
        if (tables.Dequeue().ContainsKey(key)) {
            Console.WriteLine(tables.Dequeue()[key]);
        }

        // ok: smells/csharp-lbyl-contains-key
        if (scores.ContainsKey(slots[indices.Pop()])) {
            Console.WriteLine(scores[slots[indices.Pop()]]);
        }

        // ok: smells/csharp-lbyl-contains-key
        if (levels[indices.Pop()].ContainsKey(key)) {
            Console.WriteLine(levels[indices.Pop()][key]);
        }
    }
}
