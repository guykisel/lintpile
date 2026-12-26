// lintpile-target: unreal=5.5

// ruleid: unreal/cpp-include-engine-h
#include "Engine.h"

// ok: unreal/cpp-include-engine-h
#include "CoreMinimal.h"

void AMyActor::Tick(float DeltaTime)
{
    // ruleid: unreal/cpp-tick-synchronous-load
    StaticLoadObject(UTexture::StaticClass(), nullptr, TEXT("/Engine/Icon"));
    // ruleid: unreal/cpp-tick-synchronous-load
    UStaticMesh* Mesh = LoadObject<UStaticMesh>(nullptr, TEXT("Mesh"));
}

void Namespace::Actor::Tick(float dt) {
    [] {
        // ruleid: unreal/cpp-tick-synchronous-load
        StaticLoadObject(nullptr);
    }();
    Register([] {
        // ok: unreal/cpp-tick-synchronous-load
        StaticLoadObject(nullptr);
    });
    // ruleid: unreal/cpp-tick-synchronous-load
    StaticLoadObject(nullptr);
}

void AGlobal::Tick(float dt) {
    // ruleid: unreal/cpp-tick-synchronous-load
    ::LoadObject<UObject>(nullptr, path);
    // ruleid: unreal/cpp-tick-synchronous-load
    :: /* gap */ StaticLoadObject(cls, nullptr, path);
    // ok: unreal/cpp-tick-synchronous-load
    ns::LoadObject<UObject>(nullptr, path);
    // ok: unreal/cpp-tick-synchronous-load
    ns::StaticLoadObject(cls, nullptr, path);
    // ok: unreal/cpp-tick-synchronous-load
    ::ns::LoadObject<UObject>(nullptr, path);
    // ok: unreal/cpp-tick-synchronous-load
    obj.StaticLoadObject(cls, nullptr, path);
    // ok: unreal/cpp-tick-synchronous-load
    ::LoadObject<A, B>(nullptr, path);
    // ok: unreal/cpp-tick-synchronous-load
    Register([] { ::LoadObject<UObject>(nullptr, path); });
    // ok: unreal/cpp-tick-synchronous-load
    (void)sizeof(::StaticLoadObject(cls, nullptr, path));
}

void AInspection::Tick(float dt) {
    // ok: unreal/cpp-tick-synchronous-load
    (void)sizeof(LoadObject<UObject>(nullptr, path));
    // ok: unreal/cpp-tick-synchronous-load
    (void)noexcept(StaticLoadObject(cls, nullptr, path));
    // ok: unreal/cpp-tick-synchronous-load
    using Result = decltype(LoadObject<UObject>(nullptr, path));
    // ok: unreal/cpp-tick-synchronous-load
    (void)requires { StaticLoadObject(cls, nullptr, path); };
    (void)sizeof([&] {
        // ok: unreal/cpp-tick-synchronous-load
        return StaticLoadObject(cls, nullptr, path);
    }());
    (void)noexcept /* gap */ (
        // ok: unreal/cpp-tick-synchronous-load
        LoadObject<UObject>(nullptr, path));
    // ruleid: unreal/cpp-tick-synchronous-load
    (void)LoadObject<UObject>(nullptr, path);
    // ruleid: unreal/cpp-tick-synchronous-load
    Consume(StaticLoadObject(cls, nullptr, path));
    // ruleid: unreal/cpp-tick-synchronous-load
    is_noexcept(LoadObject<UObject>(nullptr, path));
}

void Other(int Tick) {
    // ok: unreal/cpp-tick-synchronous-load
    StaticLoadObject(nullptr);
}

struct Example {
    void TickComponent(float dt) {
        // ruleid: unreal/cpp-tick-synchronous-load
        StaticLoadObject(nullptr);
        auto deferred = [] {
            // ok: unreal/cpp-tick-synchronous-load
            StaticLoadObject(nullptr);
        };
        struct Helper {
            void Other() {
                // ok: unreal/cpp-tick-synchronous-load
                StaticLoadObject(nullptr);
            }
        };
    }
};

void AMyActor::BeginPlay()
{
    // ruleid: unreal/cpp-hardcoded-game-path
    LoadObject<UTexture>(nullptr,
        TEXT("/Game/Icons/Health"));

    // ruleid: unreal/cpp-hardcoded-game-path
    LoadObject<UTexture>(nullptr, (TEXT("/Game/A")));
    // ok: unreal/cpp-hardcoded-game-path
    LoadObject<UTexture>(nullptr, (TEXT("/Engine/A")));
    // ruleid: unreal/cpp-hardcoded-game-path
    LoadObject<UTexture>(nullptr, ((TEXT((/* asset */ "/Game/B")))));

    // ok: unreal/cpp-hardcoded-game-path
    LoadObject<UTexture>(nullptr, TEXT("/Engine/Icon")); Log("/Game/Other");

    // ruleid: unreal/cpp-hardcoded-game-path
    StaticLoadObject(UTexture::StaticClass(), nullptr, TEXT("/Game/Icon"));

    // ruleid: unreal/cpp-hardcoded-game-path
    static ConstructorHelpers::FObjectFinder<UTexture> Icon(TEXT("/Game/Icon"));

    // ok: unreal/cpp-hardcoded-game-path
    FindObject<UTexture>(nullptr, TEXT("/Engine/Icon"));

    // ok: unreal/cpp-tick-synchronous-load
    UStaticMesh* Mesh = LoadObject<UStaticMesh>(nullptr, TEXT("Mesh"));
}

void ALayout::Tick(float dt) {
    // ruleid: unreal/cpp-tick-synchronous-load
    LoadObject /*gap*/ <UObject> /*gap*/ (nullptr, path);
    // ok: unreal/cpp-tick-synchronous-load
    LoadObject<A, B>(nullptr, path);
}
