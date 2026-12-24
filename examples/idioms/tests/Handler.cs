class Handler {
    void Cook() {
        // ruleid: idiom/csharp-rethrow
        try { Run(); } catch (Exception ex) { throw ex; }
        // ok: idiom/csharp-rethrow
        try { Run(); } catch (Exception ex) { throw; }
        // ok: idiom/csharp-rethrow
        try { Run(); } catch (Exception ex) { throw other; }
        // ok: idiom/csharp-rethrow
        try { Run(); } catch (Exception ex) { throw new CookException(ex); }
    }
}
