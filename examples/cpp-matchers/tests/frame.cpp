void Actor::Tick(float dt) {
    // ruleid: project/tick-rebuild
    cache.Rebuild();
    auto later = [&] {
        // ok: project/tick-rebuild
        cache.Rebuild();
    };
    // ok: project/tick-rebuild
    (void)sizeof(cache.Rebuild());
}

void Actor::Initialize() {
    // ok: project/tick-rebuild
    cache.Rebuild();
    // ruleid: project/blocking-flush
    FlushAsyncLoading();
    // ruleid: project/blocking-flush
    :: /* global */ FlushAsyncLoading();
    // ok: project/blocking-flush
    Other::FlushAsyncLoading();
    // ok: project/blocking-flush
    queue.FlushAsyncLoading();
}
