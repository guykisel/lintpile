// vetkit-target: unreal=5.5

// ruleid: unreal/cpp-include-engine-h
#include "Engine.h"

// ok: unreal/cpp-include-engine-h
#include "CoreMinimal.h"

void AMyActor::Tick(float DeltaTime)
{
    // ruleid: unreal/cpp-tick-synchronous-load
    UStaticMesh* Mesh = LoadObject<UStaticMesh>(nullptr, TEXT("Mesh"));
}

void AMyActor::BeginPlay()
{
    // ok: unreal/cpp-tick-synchronous-load
    UStaticMesh* Mesh = LoadObject<UStaticMesh>(nullptr, TEXT("Mesh"));
}
