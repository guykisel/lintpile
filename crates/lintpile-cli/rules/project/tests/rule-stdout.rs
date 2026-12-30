fn check() {
    // ruleid: project/rule-stdout
    print!("partial");
    // ruleid: project/rule-stdout
    println!();
    // ruleid: project/rule-stdout
    println /* message */ !["line"];
    // ruleid: project/rule-stdout
    r#print!("raw");
    // ok: project/rule-stdout
    let message = format!("{}", value);
    // ok: project/rule-stdout
    let _ = writeln!(buffer, "{message}");
    // ok: project/rule-stdout
    eprintln!("another stream");
    // ok: project/rule-stdout
    other::println!("custom");
    // ok: project/rule-stdout
    let _ = "println!()"; // print!("example")
    // ok: project/rule-stdout
    print(value);
}
