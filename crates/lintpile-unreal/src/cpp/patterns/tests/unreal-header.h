// lintpile-target: unreal=5.5
#pragma once

// ruleid: unreal/cpp-using-namespace-header
using namespace std;

class FMyHelper
{
public:
    void Run()
    {
        // ok: unreal/cpp-using-namespace-header
        using namespace std;
    }
};

// ok: unreal/cpp-using-namespace-header
using std::size_t;
// ok: unreal/cpp-using-namespace-header
constexpr auto Example = "using namespace std;";
// ok: unreal/cpp-using-namespace-header
// using namespace std;
