// lintpile-target: unreal=5.5
#pragma once

namespace Helpers
{
    // ruleid: unreal/cpp-using-namespace-header
    using namespace std;
}

inline void Run(bool Enabled)
{
    // ok: unreal/cpp-using-namespace-header
    using namespace std;
    if (Enabled)
    {
        // ok: unreal/cpp-using-namespace-header
        using namespace Helpers;
    }
}

inline auto Callback = [] {
    // ok: unreal/cpp-using-namespace-header
    using namespace Helpers;
};
