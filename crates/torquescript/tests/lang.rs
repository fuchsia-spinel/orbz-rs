use std::cell::RefCell;
use std::rc::Rc;
use torquescript::{Interp, Level, Value};

fn run(src: &str) -> (Interp, Vec<String>) {
    let mut it = Interp::new();
    let out = Rc::new(RefCell::new(Vec::new()));
    let o2 = out.clone();
    it.set_sink(Box::new(move |lvl, m| {
        o2.borrow_mut().push(if lvl == Level::Error { format!("ERR:{}", m) } else { m.to_string() })
    }));
    it.exec_source(src, "test.cs");
    let v = out.borrow().clone();
    (it, v)
}

fn out(src: &str) -> Vec<String> {
    run(src).1
}

#[test]
fn arithmetic_and_strings() {
    assert_eq!(out(r#"echo(1 + 2 * 3); echo(7 / 2); echo(10 % 3); echo("a" @ "b"); echo("a" SPC "b" TAB "c");"#),
        vec!["7", "3.5", "1", "ab", "a b\tc"]);
    assert_eq!(out(r#"echo("n=" @ 1 + 2);"#), vec!["n=3"]);
    assert_eq!(out(r#"echo(5 | 2); echo(6 & 3); echo(1 << 4); echo(~0 & 255);"#), vec!["7", "2", "16", "255"]);
    assert_eq!(out(r#"echo("ABC" $= "abc"); echo("ABC" !$= "abc"); echo(3 == 3.0);"#), vec!["1", "0", "1"]);
}

#[test]
fn variables_and_arrays() {
    assert_eq!(out(r#"$a[1] = 5; $a[2,3] = 7; echo($a[1] + $a[2,3]); %x[0] = "hi"; echo(%x[0]); echo($a1);"#), vec!["12", "hi", "5"]);
    assert_eq!(out(r#"%i = 5; %i++; ++%i; %i += 10; echo(%i); %s = "a"; %s @= "b"; echo(%s);"#), vec!["17", "ab"]);
    // case-insensitive names
    assert_eq!(out(r#"$Foo = 3; echo($foo); %Bar = 4; echo(%BAR);"#), vec!["3", "4"]);
}

#[test]
fn control_flow() {
    assert_eq!(out(r#"for (%i = 0; %i < 3; %i++) echo(%i); while (%j < 2) { %j++; if (%j == 1) continue; echo("j" @ %j); }"#), vec!["0", "1", "2", "j2"]);
    assert_eq!(out(r#"
        function f(%x) { switch (%x) { case 1 or 2: return "low"; case 3: return "three"; default: return "other"; } }
        echo(f(1)); echo(f(2)); echo(f(3)); echo(f(9));
        function g(%s) { switch$ (%s) { case "A": return 1; case "b": return 2; } return 0; }
        echo(g("a")); echo(g("B")); echo(g("c"));"#),
        vec!["low", "low", "three", "other", "1", "2", "0"]);
    assert_eq!(out(r#"echo(true ? "y" : "n"); echo(false ? "y" : "n"); echo(1 && 0); echo(0 || 2);"#), vec!["y", "n", "0", "1"]);
}

#[test]
fn functions_and_namespaces() {
    assert_eq!(out(r#"
        function add(%a, %b) { return %a + %b; }
        echo(add(2, 3));
        function Foo::bar(%this, %x) { return "bar" @ %x; }
        new ScriptObject(o) { class = Foo; };
        echo(o.bar(7));
        echo(Foo::bar(o, 8));
    "#), vec!["5", "bar7", "bar8"]);
}

#[test]
fn parent_and_packages() {
    assert_eq!(out(r#"
        function A::hi(%this) { return "A"; }
        function B::hi(%this) { return "B>" @ Parent::hi(%this); }
        new ScriptObject(x) { class = B; superClass = A; };
        echo(x.hi());
        package P { function A::hi(%this) { return "P>" @ Parent::hi(%this); } };
        echo(x.hi());
        activatePackage(P);
        echo(x.hi());
        deactivatePackage(P);
        echo(x.hi());
    "#), vec!["B>A", "B>A", "B>P>A", "B>A"]);
}

#[test]
fn objects_groups_datablocks() {
    let (it, o) = run(r#"
        new SimGroup(G) { new ScriptObject(c1) { v = 1; }; new ScriptObject(c2) { v = 2; }; };
        echo(G.getCount()); echo(G.getObject(1).v);
        datablock FooData(Base) { a = 1; b = 2; };
        datablock FooData(Derived : Base) { b = 3; };
        echo(Derived.a @ "," @ Derived.b);
        function ScriptObject::onAdd(%this) { echo("added " @ %this.getName()); }
        new ScriptObject(late);
        late.delete();
        echo(isObject(late));
        echo(isObject(c1));
    "#);
    assert_eq!(o, vec!["2", "2", "1,3", "added late", "0", "1"]);
    assert!(it.find_object_str("G").is_some());
}

#[test]
fn schedule_and_eval() {
    let (mut it, o) = run(r#"
        function hello(%n) { echo("hello " @ %n); }
        schedule(100, 0, hello, "a");
        %id = schedule(200, 0, hello, "b");
        cancel(%id);
        schedule(300, 0, hello, "c");
        eval("echo(\"evaled\");");
    "#);
    assert_eq!(o, vec!["evaled"]);
    it.advance_time(150);
    it.advance_time(400);
    let _ = Value::default();
}

#[test]
fn string_functions() {
    assert_eq!(out(r#"
        echo(getWord("a b c", 1)); echo(getWords("a b c d", 1, 2)); echo(getWordCount("  a   b ")); 
        echo(strpos("hello", "ll")); echo(strstr("hello", "z")); echo(strreplace("a-b-c", "-", "+"));
        echo(getField("a\tb\tc", 2)); echo(trim("  x  ")); echo(getSubStr("abcdef", 2, 3));
        %rest = nextToken("one two", tok, " "); echo(%tok @ "|" @ %rest);
        echo(stripChars("a.b.c", "."));
        echo(mFloor(2.7)); echo(strlen("abc")); echo(firstWord("x y")); echo(restWords("x y z"));
    "#), vec!["b", "b c", "2", "2", "-1", "a+b+c", "c", "x", "cde", "one|two", "abc", "2", "3", "x", "y z"]);
}

#[test]
fn tagged_strings_and_escapes() {
    assert_eq!(out(r#"%t = 'Hello'; echo(detag(%t)); echo(strlen("\x41\x42"));  echo("tab:\t|");"#), vec!["Hello", "2", "tab:\t|"]);
}

#[test]
fn instant_group() {
    let (it, o) = run(r#"
        new SimGroup(Root);
        $instantGroup = Root;
        new ScriptObject(inside);
        $instantGroup = "";
        echo(Root.getCount());
    "#);
    assert_eq!(o, vec!["1"]);
    let _ = it;
}

#[test]
fn dynamic_field_on_missing_object_errors() {
    let o = out(r#"nothing.x = 5;"#);
    assert!(o.iter().any(|l| l.starts_with("ERR:") && l.contains("Unable to find object")), "{:?}", o);
}

#[test]
fn get_section_keeps_empty_fields_like_the_engine() {
    // semantics of FUN_0042fa00 in orbz.exe: one delimiter per step, empty fields preserved
    assert_eq!(
        out(r#"echo(getSection("1^7^^tok", 0, "^")); echo(getSection("1^7^^tok", 1, "^")); echo("[" @ getSection("1^7^^tok", 2, "^") @ "]"); echo(getSection("1^7^^tok", 3, "^")); echo("[" @ getSection("1^7^^tok", 4, "^") @ "]"); echo(getSection("a b,c", 1, " ,"));"#),
        vec!["1", "7", "[]", "tok", "[]", "b"]
    );
}

#[test]
fn sim_time_follows_the_simulation_clock_in_seconds() {
    let mut it = Interp::new();
    it.eval_str("function mark() { $mark = $Sim::Time; }");
    it.schedule(2500, None, "mark", vec![]);
    it.advance_time(4000);
    assert_eq!(it.get_global("mark").as_num(), 2.5, "inside an event it is the event's time");
    assert_eq!(it.eval_str("return $Sim::Time;").as_num(), 4.0, "afterwards it is the time advanced to");
}

#[test]
fn gaussian_random_honours_mean_sigma_and_clamp() {
    let mut it = Interp::new();
    it.eval_str("setRandomSeed(7);");
    let (mut sum, n) = (0.0, 2000);
    for _ in 0..n {
        let v = it.eval_str("return getGaussianRandom(60, 10, 0, 100);").as_num();
        assert!((0.0..=100.0).contains(&v));
        sum += v;
    }
    let mean = sum / n as f64;
    assert!((mean - 60.0).abs() < 1.5, "mean was {}", mean);
    for _ in 0..200 {
        let v = it.eval_str("return getGaussianRandom(95, 50, 0, 100);").as_num();
        assert!((0.0..=100.0).contains(&v), "clamped, got {}", v);
    }
    assert_eq!(it.eval_str("return getGaussianRandom(42, 0, 0, 100);").as_num(), 42.0);
}
