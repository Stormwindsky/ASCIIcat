use crate::load::Target;
use serde_json::{json, Value};
use std::{collections::HashMap, rc::Rc, time::{Duration, Instant}};

#[derive(Clone)]
pub struct Sprite {
    pub uid: u64, pub t: usize, pub x: f64, pub y: f64, pub dir: f64, pub size: f64,
    pub costume: usize, pub visible: bool, pub ghost: f64, pub style: String,
    pub vars: HashMap<String, Value>,
}

enum Frame {
    Seq(Option<String>),
    Repeat(String, i64),
    Loop(String),
    Until(String),
    WaitUntil(String),
    Sleep(Instant),
    Glide(Instant, f64, (f64, f64), (f64, f64)),
    Children(Vec<u64>),
    Call(bool),
}

struct Thread { id: u64, uid: u64, hat: String, stack: Vec<Frame>, args: Vec<HashMap<String, Value>>, warp: u32, dead: bool }

pub struct Engine {
    pub targets: Rc<Vec<Target>>,
    pub sprites: Vec<Sprite>, // draw order, stage first
    threads: Vec<Thread>,
    next_id: u64,
    pub keys: HashMap<String, Instant>,
    pub mouse: (f64, f64, bool),
    timer: Instant,
    seed: u64,
}

pub fn text(v: &Value) -> String {
    match v {
        Value::String(s) => s.clone(),
        Value::Number(n) => { let f = n.as_f64().unwrap_or(0.0); format!("{f}") }
        Value::Bool(b) => b.to_string(),
        _ => String::new(),
    }
}
fn parse(v: &Value) -> Option<f64> {
    match v {
        Value::Bool(b) => Some(*b as u8 as f64),
        _ => v.as_f64().or_else(|| v.as_str()?.trim().parse().ok()).filter(|f: &f64| !f.is_nan()),
    }
}
fn num(v: &Value) -> f64 { parse(v).unwrap_or(0.0) }
fn truth(v: &Value) -> bool { !matches!(text(v).to_lowercase().as_str(), "" | "0" | "false") }
fn compare(a: &Value, b: &Value) -> std::cmp::Ordering {
    match (parse(a), parse(b)) {
        (Some(x), Some(y)) => x.total_cmp(&y),
        _ => text(a).to_lowercase().cmp(&text(b).to_lowercase()),
    }
}
fn field<'a>(b: &'a Value, n: &str) -> &'a str { b["fields"][n][0].as_str().unwrap_or("") }
fn var_id<'a>(b: &'a Value, n: &str) -> &'a str { b["fields"][n][1].as_str().unwrap_or("") }
fn sub(b: &Value, n: &str) -> Option<String> { b["inputs"][n][1].as_str().map(String::from) }

impl Engine {
    pub fn new(data: &Value, targets: Vec<Target>) -> Self {
        let mut list: Vec<(i64, Sprite)> = data["targets"].as_array().unwrap().iter().enumerate().map(|(i, t)| {
            let f = |k: &str, d: f64| t[k].as_f64().unwrap_or(d);
            let mut vars = HashMap::new();
            for kind in ["variables", "lists"] {
                for (k, v) in t[kind].as_object().into_iter().flatten() { vars.insert(k.clone(), v[1].clone()); }
            }
            (t["layerOrder"].as_i64().unwrap_or(0), Sprite {
                uid: i as u64, t: i, x: f("x", 0.0), y: f("y", 0.0), dir: f("direction", 90.0),
                size: f("size", 100.0), costume: f("currentCostume", 0.0) as usize,
                visible: t["visible"].as_bool().unwrap_or(true), ghost: 0.0,
                style: t["rotationStyle"].as_str().unwrap_or("all around").into(), vars,
            })
        }).collect();
        list.sort_by_key(|s| s.0);
        let next_id = list.len() as u64;
        let now = Instant::now();
        let mut e = Engine { targets: Rc::new(targets), sprites: list.into_iter().map(|s| s.1).collect(),
            threads: vec![], next_id, keys: HashMap::new(), mouse: (0.0, 0.0, false), timer: now, seed: 0x2545F4914F6CDD1D };
        e.fire("event_whenflagclicked", "", None);
        e
    }

    fn index(&self, uid: u64) -> Option<usize> { self.sprites.iter().position(|s| s.uid == uid) }
    fn original(&self, name: &str) -> Option<usize> { self.sprites.iter().position(|s| self.targets[s.t].name == name) }
    fn rand(&mut self) -> f64 {
        self.seed ^= self.seed << 13; self.seed ^= self.seed >> 7; self.seed ^= self.seed << 17;
        (self.seed % 1_000_000) as f64 / 1_000_000.0
    }

    /// Start every script whose hat matches; returns the new thread ids.
    pub fn fire(&mut self, op: &str, arg: &str, only: Option<u64>) -> Vec<u64> {
        let targets = self.targets.clone();
        let mut started = vec![];
        for s in self.sprites.iter().rev() {
            if only.is_some_and(|u| u != s.uid) { continue; }
            for (id, b) in targets[s.t].blocks.as_object().into_iter().flatten() {
                if b["opcode"] != op { continue; }
                let want = b["fields"].as_object().and_then(|f| f.values().next()).and_then(|v| v[0].as_str());
                if want.is_some_and(|w| !w.eq_ignore_ascii_case(arg) && !(w == "any" && !arg.is_empty())) { continue; }
                let running = self.threads.iter_mut().find(|t| !t.dead && t.uid == s.uid && t.hat == *id);
                if let Some(t) = running {
                    if op == "event_whenkeypressed" { continue; }
                    t.dead = true;
                }
                self.next_id += 1;
                started.push(self.next_id);
                self.threads.push(Thread { id: self.next_id, uid: s.uid, hat: id.clone(),
                    stack: vec![Frame::Seq(b["next"].as_str().map(String::from))], args: vec![], warp: 0, dead: false });
            }
        }
        started
    }

    pub fn tick(&mut self) {
        let start = Instant::now();
        let mut i = 0;
        while i < self.threads.len() {
            if !self.threads[i].dead {
                let mut stack = std::mem::take(&mut self.threads[i].stack);
                while !stack.is_empty() && !self.threads[i].dead {
                    let yielded = self.step(i, &mut stack);
                    if yielded && (self.threads[i].warp == 0 || start.elapsed() > Duration::from_millis(200)) { break; }
                }
                self.threads[i].dead |= stack.is_empty();
                self.threads[i].stack = stack;
            }
            i += 1;
        }
        self.threads.retain(|t| !t.dead);
    }

    /// Runs one step of a thread; true means "yield until the next frame".
    fn step(&mut self, i: usize, st: &mut Vec<Frame>) -> bool {
        let targets = self.targets.clone();
        let Some(s) = self.index(self.threads[i].uid) else { st.clear(); return true };
        let blocks = &targets[self.sprites[s].t].blocks;
        match st.pop().unwrap() {
            Frame::Seq(Some(id)) => {
                st.push(Frame::Seq(blocks[&id]["next"].as_str().map(String::from)));
                return self.exec(i, s, &id, st);
            }
            Frame::Seq(None) => {}
            Frame::Repeat(id, n) => {
                if n > 0 { st.push(Frame::Repeat(id.clone(), n - 1)); st.push(Frame::Seq(Some(id))); }
                return true;
            }
            Frame::Loop(id) => { st.push(Frame::Loop(id.clone())); st.push(Frame::Seq(Some(id))); return true; }
            Frame::Until(id) => {
                let b = &blocks[&id];
                if !truth(&self.input(i, s, b, "CONDITION")) {
                    st.push(Frame::Until(id.clone()));
                    st.push(Frame::Seq(sub(b, "SUBSTACK")));
                    return true;
                }
            }
            Frame::WaitUntil(id) => if !truth(&self.input(i, s, &blocks[&id], "CONDITION")) {
                st.push(Frame::WaitUntil(id)); return true;
            },
            Frame::Sleep(t) => if Instant::now() < t { st.push(Frame::Sleep(t)); return true; },
            Frame::Glide(t, secs, a, b) => {
                let p = (t.elapsed().as_secs_f64() / secs.max(0.001)).min(1.0);
                self.sprites[s].x = a.0 + (b.0 - a.0) * p;
                self.sprites[s].y = a.1 + (b.1 - a.1) * p;
                if p < 1.0 { st.push(Frame::Glide(t, secs, a, b)); return true; }
            }
            Frame::Children(ids) => if self.threads.iter().any(|t| !t.dead && ids.contains(&t.id)) {
                st.push(Frame::Children(ids)); return true;
            },
            Frame::Call(warp) => { self.threads[i].args.pop(); if warp { self.threads[i].warp -= 1; } }
        }
        false
    }

    fn input(&mut self, i: usize, s: usize, b: &Value, name: &str) -> Value {
        let v = &b["inputs"][name][1];
        if let Some(id) = v.as_str() {
            let targets = self.targets.clone();
            return self.eval(i, s, &targets[self.sprites[s].t].blocks[id]);
        }
        match v[0].as_i64() {
            Some(12 | 13) => self.get(s, v[2].as_str().unwrap_or("")),
            _ => v[1].clone(),
        }
    }

    fn slot(&mut self, s: usize, id: &str) -> &mut Value {
        let owner = if self.sprites[s].vars.contains_key(id) { s } else { 0 };
        self.sprites[owner].vars.entry(id.to_string()).or_insert(json!(0))
    }
    fn get(&mut self, s: usize, id: &str) -> Value {
        match self.slot(s, id) {
            Value::Array(a) => {
                let parts: Vec<String> = a.iter().map(text).collect();
                let sep = if parts.iter().all(|p| p.chars().count() == 1) { "" } else { " " };
                json!(parts.join(sep))
            }
            v => v.clone(),
        }
    }
    fn list(&mut self, s: usize, id: &str) -> &mut Vec<Value> {
        let v = self.slot(s, id);
        if !v.is_array() { *v = json!([]); }
        v.as_array_mut().unwrap()
    }

    fn eval(&mut self, i: usize, s: usize, b: &Value) -> Value {
        let op = b["opcode"].as_str().unwrap_or("");
        macro_rules! v { ($n:expr) => { self.input(i, s, b, $n) } }
        macro_rules! n { ($n:expr) => { num(&v!($n)) } }
        match op {
            "operator_add" => json!(n!("NUM1") + n!("NUM2")),
            "operator_subtract" => json!(n!("NUM1") - n!("NUM2")),
            "operator_multiply" => json!(n!("NUM1") * n!("NUM2")),
            "operator_divide" => json!(n!("NUM1") / n!("NUM2")),
            "operator_mod" => { let (a, m) = (n!("NUM1"), n!("NUM2")); json!(a - m * (a / m).floor()) }
            "operator_round" => json!(n!("NUM").round()),
            "operator_random" => {
                let (a, c) = (n!("FROM"), n!("TO"));
                let (lo, hi) = (a.min(c), a.max(c));
                let r = self.rand();
                if lo.fract() == 0.0 && hi.fract() == 0.0 { json!(lo + (r * (hi - lo + 1.0)).floor()) } else { json!(lo + r * (hi - lo)) }
            }
            "operator_equals" => json!(compare(&v!("OPERAND1"), &v!("OPERAND2")).is_eq()),
            "operator_gt" => json!(compare(&v!("OPERAND1"), &v!("OPERAND2")).is_gt()),
            "operator_lt" => json!(compare(&v!("OPERAND1"), &v!("OPERAND2")).is_lt()),
            "operator_and" => json!(truth(&v!("OPERAND1")) && truth(&v!("OPERAND2"))),
            "operator_or" => json!(truth(&v!("OPERAND1")) || truth(&v!("OPERAND2"))),
            "operator_not" => json!(!truth(&v!("OPERAND"))),
            "operator_join" => json!(text(&v!("STRING1")) + &text(&v!("STRING2"))),
            "operator_length" => json!(text(&v!("STRING")).chars().count()),
            "operator_letter_of" => { let k = n!("LETTER") as usize; json!(text(&v!("STRING")).chars().nth(k.wrapping_sub(1)).map(String::from).unwrap_or_default()) }
            "operator_contains" => json!(text(&v!("STRING1")).to_lowercase().contains(&text(&v!("STRING2")).to_lowercase())),
            "operator_mathop" => {
                let x = n!("NUM");
                json!(match field(b, "OPERATOR") {
                    "abs" => x.abs(), "floor" => x.floor(), "ceiling" => x.ceil(), "sqrt" => x.sqrt(),
                    "sin" => x.to_radians().sin(), "cos" => x.to_radians().cos(), "tan" => x.to_radians().tan(),
                    "asin" => x.asin().to_degrees(), "acos" => x.acos().to_degrees(), "atan" => x.atan().to_degrees(),
                    "ln" => x.ln(), "log" => x.log10(), "e ^" => x.exp(), _ => 10f64.powf(x),
                })
            }
            "data_itemoflist" => { let k = n!("INDEX") as usize; self.list(s, var_id(b, "LIST")).get(k.wrapping_sub(1)).cloned().unwrap_or(json!("")) }
            "data_itemnumoflist" => { let x = v!("ITEM"); json!(self.list(s, var_id(b, "LIST")).iter().position(|y| compare(y, &x).is_eq()).map_or(0, |p| p + 1)) }
            "data_lengthoflist" => json!(self.list(s, var_id(b, "LIST")).len()),
            "data_listcontainsitem" => { let x = v!("ITEM"); json!(self.list(s, var_id(b, "LIST")).iter().any(|y| compare(y, &x).is_eq())) }
            "argument_reporter_string_number" | "argument_reporter_boolean" =>
                self.threads[i].args.last().and_then(|a| a.get(field(b, "VALUE"))).cloned().unwrap_or(json!(0)),
            "motion_xposition" => json!(self.sprites[s].x),
            "motion_yposition" => json!(self.sprites[s].y),
            "motion_direction" => json!(self.sprites[s].dir),
            "looks_size" => json!(self.sprites[s].size),
            "looks_costumenumbername" => {
                let c = &self.sprites[s];
                if field(b, "NUMBER_NAME") == "name" { json!(self.targets[c.t].costumes[c.costume].name) } else { json!(c.costume + 1) }
            }
            "sensing_timer" => json!(self.timer.elapsed().as_secs_f64()),
            "sensing_username" => json!(""),
            "sensing_mousex" => json!(self.mouse.0),
            "sensing_mousey" => json!(self.mouse.1),
            "sensing_mousedown" => json!(self.mouse.2),
            "sensing_keypressed" => {
                let k = text(&v!("KEY_OPTION")).to_lowercase();
                json!(if k == "any" { !self.keys.is_empty() } else { self.keys.contains_key(&k) })
            }
            "sensing_of" => {
                let name = text(&v!("OBJECT"));
                let name = if name == "_stage_" { "Stage".into() } else { name };
                let Some(o) = self.original(&name) else { return json!(0) };
                let c = &self.sprites[o];
                match field(b, "PROPERTY") {
                    "x position" => json!(c.x), "y position" => json!(c.y), "direction" => json!(c.dir),
                    "size" => json!(c.size), "costume #" | "backdrop #" => json!(c.costume + 1),
                    "costume name" | "backdrop name" => json!(self.targets[c.t].costumes[c.costume].name),
                    wanted => {
                        let data_name = self.targets[c.t].blocks.as_object().into_iter().flat_map(|m| m.values())
                            .find(|x| x["fields"]["VARIABLE"][0] == wanted).map(|x| var_id(x, "VARIABLE").to_string());
                        data_name.map_or(json!(0), |id| self.get(o, &id))
                    }
                }
            }
            "sensing_distanceto" => {
                let t = v!("DISTANCETOMENU");
                let (x, y) = self.point(&text(&t), s);
                json!((x - self.sprites[s].x).hypot(y - self.sprites[s].y))
            }
            "sensing_touchingobject" => { let n = text(&v!("TOUCHINGOBJECTMENU")); json!(self.touching(s, &n)) }
            "sensing_touchingcolor" => { let c = text(&v!("COLOR")); json!(self.touching_color(s, &c)) }
            // menu shadow blocks: the value is the first field
            _ => b["fields"].as_object().and_then(|f| f.values().next()).map_or(json!(0), |f| f[0].clone()),
        }
    }

    fn point(&mut self, name: &str, s: usize) -> (f64, f64) {
        match name {
            "_mouse_" => (self.mouse.0, self.mouse.1),
            "_random_" => (self.rand() * 480.0 - 240.0, self.rand() * 360.0 - 180.0),
            n => self.original(n).map_or((self.sprites[s].x, self.sprites[s].y), |o| (self.sprites[o].x, self.sprites[o].y)),
        }
    }

    fn set_costume(&mut self, s: usize, v: &Value) {
        let list = &self.targets[self.sprites[s].t].costumes;
        let len = list.len().max(1) as i64;
        let cur = self.sprites[s].costume as i64;
        let named = list.iter().position(|c| v.is_string() && c.name == text(v)).map(|p| p as i64);
        let k = named.or_else(|| match text(v).as_str() {
            "next costume" | "next backdrop" => Some(cur + 1),
            "previous backdrop" => Some(cur - 1),
            _ => parse(v).map(|n| n.round() as i64 - 1),
        });
        if let Some(k) = k { self.sprites[s].costume = k.rem_euclid(len) as usize; }
        if s == 0 {
            let name = self.targets[self.sprites[0].t].costumes[self.sprites[0].costume].name.clone();
            self.fire("event_whenbackdropswitchesto", &name, None);
        }
    }

    fn exec(&mut self, i: usize, s: usize, id: &str, st: &mut Vec<Frame>) -> bool {
        let targets = self.targets.clone();
        let target = &targets[self.sprites[s].t];
        let b = &target.blocks[id];
        let uid = self.sprites[s].uid;
        macro_rules! v { ($n:expr) => { self.input(i, s, b, $n) } }
        macro_rules! n { ($n:expr) => { num(&v!($n)) } }
        macro_rules! me { () => { self.sprites[s] } }
        let wait = |secs: f64| Frame::Sleep(Instant::now() + Duration::from_secs_f64(secs.clamp(0.0, 1e6)));
        match b["opcode"].as_str().unwrap_or("") {
            "control_wait" => { st.push(wait(n!("DURATION"))); return true; }
            "control_wait_until" => st.push(Frame::WaitUntil(id.into())),
            "control_repeat" => {
                let times = n!("TIMES").round() as i64;
                if let Some(body) = sub(b, "SUBSTACK") {
                    if times > 0 { st.push(Frame::Repeat(body.clone(), times - 1)); st.push(Frame::Seq(Some(body))); }
                }
            }
            "control_forever" => if let Some(body) = sub(b, "SUBSTACK") { st.push(Frame::Loop(body.clone())); st.push(Frame::Seq(Some(body))); },
            "control_repeat_until" => st.push(Frame::Until(id.into())),
            "control_if" => if truth(&v!("CONDITION")) { st.push(Frame::Seq(sub(b, "SUBSTACK"))); },
            "control_if_else" => { let k = if truth(&v!("CONDITION")) { "SUBSTACK" } else { "SUBSTACK2" }; st.push(Frame::Seq(sub(b, k))); }
            "control_stop" => match field(b, "STOP_OPTION") {
                "all" => { self.threads.iter_mut().for_each(|t| t.dead = true); self.sprites.retain(|c| c.uid < targets.len() as u64); }
                "this script" => {
                    while let Some(f) = st.pop() {
                        if let Frame::Call(w) = f { st.push(Frame::Call(w)); break; }
                    }
                }
                _ => { let me_id = self.threads[i].id; self.threads.iter_mut().filter(|t| t.uid == uid && t.id != me_id).for_each(|t| t.dead = true); }
            },
            "control_create_clone_of" => {
                let name = text(&v!("CLONE_OPTION"));
                let src = if name == "_myself_" { Some(s) } else { self.original(&name) };
                if let Some(src) = src.filter(|_| self.sprites.len() < 300 + targets.len()) {
                    let mut c = self.sprites[src].clone();
                    self.next_id += 1;
                    c.uid = self.next_id;
                    let new = c.uid;
                    self.sprites.insert(src, c);
                    self.fire("control_start_as_clone", "", Some(new));
                }
            }
            "control_delete_this_clone" => if uid >= targets.len() as u64 {
                self.sprites.remove(s);
                self.threads.iter_mut().filter(|t| t.uid == uid).for_each(|t| t.dead = true);
                st.clear();
            },
            "event_broadcast" => { let m = text(&v!("BROADCAST_INPUT")); self.fire("event_whenbroadcastreceived", &m, None); }
            "event_broadcastandwait" => {
                let m = text(&v!("BROADCAST_INPUT"));
                let ids = self.fire("event_whenbroadcastreceived", &m, None);
                st.push(Frame::Children(ids)); return true;
            }
            "procedures_call" => {
                let code = b["mutation"]["proccode"].as_str().unwrap_or("");
                if let Some(p) = target.procs.get(code) {
                    let mut args = HashMap::new();
                    for (arg, name) in p.ids.iter().zip(&p.names) { args.insert(name.clone(), v!(arg)); }
                    if st.len() < 2000 {
                        self.threads[i].args.push(args);
                        if p.warp { self.threads[i].warp += 1; }
                        st.push(Frame::Call(p.warp));
                        st.push(Frame::Seq(p.body.clone()));
                    }
                }
            }
            "data_setvariableto" => { let x = v!("VALUE"); *self.slot(s, var_id(b, "VARIABLE")) = x; }
            "data_changevariableby" => { let d = n!("VALUE"); let x = self.slot(s, var_id(b, "VARIABLE")); *x = json!(num(x) + d); }
            "data_addtolist" => { let x = v!("ITEM"); let l = self.list(s, var_id(b, "LIST")); if l.len() < 200_000 { l.push(x); } }
            "data_deletealloflist" => self.list(s, var_id(b, "LIST")).clear(),
            "data_deleteoflist" => {
                let k = v!("INDEX"); let l = self.list(s, var_id(b, "LIST"));
                if text(&k) == "all" { l.clear(); }
                else { let k = if text(&k) == "last" { l.len() } else { num(&k) as usize }; if k >= 1 && k <= l.len() { l.remove(k - 1); } }
            }
            "data_insertatlist" => { let (x, k) = (v!("ITEM"), n!("INDEX") as usize); let l = self.list(s, var_id(b, "LIST")); if k >= 1 && k <= l.len() + 1 { l.insert(k - 1, x); } }
            "data_replaceitemoflist" => { let (x, k) = (v!("ITEM"), n!("INDEX") as usize); let l = self.list(s, var_id(b, "LIST")); if k >= 1 && k <= l.len() { l[k - 1] = x; } }
            "motion_gotoxy" => { let (x, y) = (n!("X"), n!("Y")); me!().x = x; me!().y = y; }
            "motion_goto" => { let t = text(&v!("TO")); (me!().x, me!().y) = self.point(&t, s); }
            "motion_setx" => me!().x = n!("X"),
            "motion_sety" => me!().y = n!("Y"),
            "motion_changexby" => { let d = n!("DX"); me!().x += d; }
            "motion_changeyby" => { let d = n!("DY"); me!().y += d; }
            "motion_movesteps" => { let d = n!("STEPS"); let a = me!().dir.to_radians(); me!().x += d * a.sin(); me!().y += d * a.cos(); }
            "motion_pointindirection" => me!().dir = n!("DIRECTION"),
            "motion_turnright" => { let d = n!("DEGREES"); me!().dir += d; }
            "motion_turnleft" => { let d = n!("DEGREES"); me!().dir -= d; }
            "motion_pointtowards" => { let t = text(&v!("TOWARDS")); let (x, y) = self.point(&t, s); me!().dir = (x - me!().x).atan2(y - me!().y).to_degrees(); }
            "motion_setrotationstyle" => me!().style = field(b, "STYLE").into(),
            "motion_glidesecstoxy" => {
                let (secs, x, y) = (n!("SECS"), n!("X"), n!("Y"));
                st.push(Frame::Glide(Instant::now(), secs, (me!().x, me!().y), (x, y))); return true;
            }
            "looks_show" => me!().visible = true,
            "looks_hide" => me!().visible = false,
            "looks_setsizeto" => me!().size = n!("SIZE").clamp(1.0, 1000.0),
            "looks_changesizeby" => { let d = n!("CHANGE"); me!().size = (me!().size + d).clamp(1.0, 1000.0); }
            "looks_seteffectto" => if field(b, "EFFECT").eq_ignore_ascii_case("ghost") { me!().ghost = n!("VALUE").clamp(0.0, 100.0); },
            "looks_changeeffectby" => if field(b, "EFFECT").eq_ignore_ascii_case("ghost") { let d = n!("CHANGE"); me!().ghost = (me!().ghost + d).clamp(0.0, 100.0); },
            "looks_cleargraphiceffects" => me!().ghost = 0.0,
            "looks_switchcostumeto" => { let c = v!("COSTUME"); self.set_costume(s, &c); }
            "looks_nextcostume" => self.set_costume(s, &json!("next costume")),
            "looks_switchbackdropto" => { let c = v!("BACKDROP"); self.set_costume(0, &c); }
            "looks_nextbackdrop" => self.set_costume(0, &json!("next backdrop")),
            "looks_gotofrontback" => if s > 0 { let c = self.sprites.remove(s); let k = if field(b, "FRONT_BACK") == "front" { self.sprites.len() } else { 1 }; self.sprites.insert(k, c); },
            "looks_goforwardbackwardlayers" => if s > 0 {
                let mut d = n!("NUM") as i64;
                if field(b, "FORWARD_BACKWARD") == "backward" { d = -d; }
                let c = self.sprites.remove(s);
                let k = (s as i64 + d).clamp(1, self.sprites.len() as i64) as usize;
                self.sprites.insert(k, c);
            },
            _ => {} // sound, pen and monitors are not supported yet
        }
        false
    }
}
