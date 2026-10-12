//! A tiny mock Canvas: enough REST and GraphQL to drive the CLI end to end.
// Each test binary uses a different subset of the helpers.
#![allow(dead_code)]
use jiff::{SignedDuration, Timestamp};
use serde_json::{Value, json};
use std::io::{Read, Write};
use std::net::{TcpListener, TcpStream};
use std::sync::{Arc, Mutex};

#[derive(Clone, Default)]
pub struct Fixture {
    pub base: String,
    pub attempts: u32,
    pub fail_writes: Option<u16>,
    pub posts: Vec<String>,
    pub lab_score: Option<f64>,
    pub announcement_2: bool,
    pub graphql_broken: bool,
    pub token_rejected: bool,
}

pub struct Canvas {
    pub base: String,
    state: Arc<Mutex<(Fixture, Vec<String>)>>,
}

impl Canvas {
    pub fn start(fixture: Fixture) -> Self {
        let listener = TcpListener::bind("127.0.0.1:0").unwrap();
        let base = format!("http://{}", listener.local_addr().unwrap());
        let state = Arc::new(Mutex::new((Fixture { base: base.clone(), ..fixture }, Vec::new())));
        let shared = state.clone();
        std::thread::spawn(move || {
            for stream in listener.incoming().flatten() {
                let shared = shared.clone();
                std::thread::spawn(move || serve(stream, &shared));
            }
        });
        Self { base, state }
    }
    pub fn requests(&self) -> usize {
        self.state.lock().unwrap().1.len()
    }
    pub fn paths(&self) -> Vec<String> {
        self.state.lock().unwrap().1.clone()
    }
    pub fn fixture(&self) -> Fixture {
        self.state.lock().unwrap().0.clone()
    }
    pub fn update(&self, change: impl FnOnce(&mut Fixture)) {
        change(&mut self.state.lock().unwrap().0);
    }
}

fn serve(mut stream: TcpStream, state: &Mutex<(Fixture, Vec<String>)>) {
    loop {
        let Some((method, target, headers, body)) = read(&mut stream) else { return };
        let (status, payload, extra) = {
            let mut guard = state.lock().unwrap();
            guard.1.push(format!("{method} {target}"));
            route(&mut guard.0, &method, &target, &headers, &body)
        };
        let response = format!("HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\n{extra}\r\n{payload}", payload.len());
        if stream.write_all(response.as_bytes()).is_err() {
            return;
        }
    }
}

fn read(stream: &mut TcpStream) -> Option<(String, String, String, String)> {
    let mut bytes = Vec::new();
    let mut chunk = [0_u8; 8192];
    let end = loop {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            return None;
        }
        bytes.extend_from_slice(&chunk[..n]);
        if let Some(i) = bytes.windows(4).position(|w| w == b"\r\n\r\n") {
            break i + 4;
        }
    };
    let head = String::from_utf8_lossy(&bytes[..end]).to_string();
    let mut parts = head.lines().next()?.split_whitespace();
    let (method, target) = (parts.next()?.to_string(), parts.next()?.to_string());
    let length: usize = head.lines().find_map(|l| l.split_once(':').filter(|(k, _)| k.eq_ignore_ascii_case("content-length")).and_then(|(_, v)| v.trim().parse().ok())).unwrap_or(0);
    while bytes.len() < end + length {
        let n = stream.read(&mut chunk).ok()?;
        if n == 0 {
            break;
        }
        bytes.extend_from_slice(&chunk[..n]);
    }
    Some((method, target, head.to_ascii_lowercase(), String::from_utf8_lossy(&bytes[end..]).to_string()))
}

/// Times relative to one fixed "now" per test process, so repeated reads are stable like Canvas.
fn at(hours: i64) -> String {
    static NOW: std::sync::OnceLock<Timestamp> = std::sync::OnceLock::new();
    let now = NOW.get_or_init(|| Timestamp::from_second(Timestamp::now().as_second()).unwrap());
    now.checked_add(SignedDuration::from_hours(hours)).unwrap().to_string()
}

fn assignments(f: &Fixture) -> Vec<Value> {
    let lab_sub = match f.lab_score {
        Some(score) => json!({"workflow_state":"graded","score":score,"grade":score.to_string(),"submitted_at":at(-2),"graded_at":at(-1),"posted_at":at(-1),"late":false,"missing":false,"attempt":1}),
        None => json!({"workflow_state":"unsubmitted","late":false,"missing":false,"attempt":0}),
    };
    vec![
        json!({"id":"101","course":"1","name":"Lab 4 report","due_at":at(48),"points_possible":20.0,"submission_types":["online_upload"],"assignment_group_id":"11","published":true,"submission":lab_sub}),
        json!({"id":"102","course":"2","name":"Reading response 3","due_at":at(-96),"points_possible":10.0,"submission_types":["online_text_entry"],"assignment_group_id":"21","published":true,"submission":{"workflow_state":"unsubmitted","missing":true,"late":false}}),
        json!({"id":"104","course":"1","name":"Week 7 discussion","due_at":at(100),"points_possible":5.0,"submission_types":["discussion_topic"],"assignment_group_id":"11","published":true,"discussion_topic":{"id":"301"},"submission":{"workflow_state":"unsubmitted"}}),
        json!({"id":"103","course":"2","name":"Essay","due_at":at(240),"points_possible":50.0,"submission_types":["online_upload"],"assignment_group_id":"21","published":true,"submission":{"workflow_state":"unsubmitted","missing":false}}),
    ]
}

fn route(f: &mut Fixture, method: &str, target: &str, headers: &str, body: &str) -> (u16, String, String) {
    if f.token_rejected {
        return (401, r#"{"status":"unauthenticated","errors":[{"message":"Invalid access token."}]}"#.into(), String::new());
    }
    let path = target.split('?').next().unwrap_or("");
    let ok = |value: Value| (200, value.to_string(), String::new());
    match (method, path) {
        ("GET", "/api/v1/users/self/profile") => ok(json!({"id":"7","name":"Student","time_zone":"UTC"})),
        ("GET", "/api/v1/courses") => ok(json!([
            {"id":"1","name":"Biology","course_code":"BIO","term":{"name":"Fall"},"teachers":[{"display_name":"Ms. Lee"}],"enrollments":[{"type":"student","computed_current_score":91.2,"computed_current_grade":"A-"}],"apply_assignment_group_weights":true},
            {"id":"2","name":"History","course_code":"HIST","teachers":[{"display_name":"Mr. Ruiz"}],"enrollments":[{"type":"student","computed_current_score":84.0,"computed_current_grade":"B"}]}
        ])),
        ("POST", "/api/graphql") => {
            if f.graphql_broken {
                return ok(json!({"data":null,"errors":[{"message":"boom"}]}));
            }
            // Aliased per-course query: `c0: course(id: "1") { ...C }`.
            let wanted: Vec<(String, String)> = body.split("course(id: \\\"").skip(1).filter_map(|rest| rest.split("\\\"").next().map(str::to_string)).enumerate().map(|(i, id)| (format!("c{i}"), id)).collect();
            let mut courses = serde_json::Map::new();
            for (alias, course) in wanted.iter().filter(|(_, id)| id == "1" || id == "2") {
                let course = course.as_str();
                let mine: Vec<Value> = assignments(&*f).into_iter().filter(|a| a["course"] == course).collect();
                let nodes: Vec<Value> = mine.iter().map(|a| json!({"_id":a["id"],"name":a["name"],"dueAt":a["due_at"],"pointsPossible":a["points_possible"],"submissionTypes":a["submission_types"],"assignmentGroupId":a["assignment_group_id"],"published":true,"discussion":a.get("discussion_topic").map(|t| json!({"_id":t["id"]}))})).collect();
                let subs: Vec<Value> = mine
                    .iter()
                    .map(|a| {
                        let s = &a["submission"];
                        json!({"assignmentId":a["id"],"state":s["workflow_state"],"submittedAt":s["submitted_at"],"gradedAt":s["graded_at"],"score":s["score"],"grade":s["grade"],"missing":s["missing"],"late":s["late"],"excused":false,"gradeHidden":false,"attempt":s["attempt"],"unreadCommentCount":0})
                    })
                    .collect();
                let groups = if course == "1" { json!([{"_id":"11","name":"Labs","groupWeight":40.0,"rules":null},{"_id":"12","name":"Tests","groupWeight":60.0,"rules":{"dropLowest":1,"dropHighest":0,"neverDrop":[]}}]) } else { json!([{"_id":"21","name":"Work","groupWeight":0.0}]) };
                courses.insert(alias.clone(), json!({"_id":course,"applyGroupWeights":course == "1","assignmentGroupsConnection":{"nodes":groups},"assignmentsConnection":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":nodes},"submissionsConnection":{"pageInfo":{"hasNextPage":false,"endCursor":null},"nodes":subs}}));
            }
            ok(json!({"data": Value::Object(courses)}))
        }
        ("GET", "/api/v1/announcements") => {
            let mut list = vec![json!({"id":"201","title":"Lab moved to room 204","posted_at":at(-20),"context_code":"course_1","message":"<p>See you there</p>"})];
            if f.announcement_2 {
                list.insert(0, json!({"id":"202","title":"Quiz Friday","posted_at":at(-1),"context_code":"course_2","message":"<p>Chapters 3-4</p>"}));
            }
            ok(Value::Array(list))
        }
        ("GET", "/api/v1/planner/items") => {
            if headers.contains("if-none-match: \"p1\"") {
                return (304, String::new(), String::new());
            }
            (200, "[]".into(), "ETag: \"p1\"\r\n".into())
        }
        ("GET", "/api/v1/conversations/unread_count") => ok(json!({"unread_count":"2"})),
        ("POST", "/api/v1/courses/1/assignments/101/submissions") => {
            f.posts.push(body.to_string());
            if let Some(code) = f.fail_writes {
                return (code, r#"{"errors":[{"message":"nope"}]}"#.into(), String::new());
            }
            f.attempts += 1;
            ok(json!({"id":"s1","attempt":f.attempts,"workflow_state":"submitted"}))
        }
        ("POST", "/api/v1/courses/1/assignments/101/submissions/self/files") => ok(json!({"upload_url": format!("{}/upload", f.base),"upload_params":{"key":"abc"}})),
        ("POST", "/upload") => {
            f.posts.push(format!("upload {} bytes", body.len()));
            (201, "{}".into(), format!("Location: {}/api/v1/files/555/create_success\r\n", f.base))
        }
        ("GET", "/api/v1/files/901") => ok(json!({"id":"901","display_name":"Lab4 template.docx","size":11,"url": format!("{}/files/901/download?verifier=secret", f.base)})),
        ("GET", "/files/901/download") => (302, String::new(), format!("Location: {}/storage/lab4\r\n", f.base)),
        ("GET", "/storage/lab4") => (200, "DOCX-BYTES!".into(), String::new()),
        ("GET", "/api/v1/files/555/create_success") => ok(json!({"id":"555"})),
        ("POST", "/api/v1/courses/1/discussion_topics/301/entries") => {
            f.posts.push(body.to_string());
            ok(json!({"id":"e9","message":"hi"}))
        }
        ("GET", "/api/v1/courses/1/discussion_topics/301/entries") => ok(json!([{"id":"e9"}])),
        ("GET", "/api/v1/courses/1/discussion_topics/301") => ok(json!({"id":"301","title":"Week 7","locked":false})),
        ("GET", "/api/v1/courses/1/assignments/101") => ok(json!({
            "id":"101","name":"Lab 4 report","due_at":at(48),"points_possible":20.0,
            "submission_types":["online_upload","online_text_entry"],"allowed_extensions":["pdf","docx","txt"],"allowed_attempts":2,"can_submit":true,
            "submission":{"attempt":f.attempts,"workflow_state":if f.attempts > 0 {"submitted"} else {"unsubmitted"}},
            "description":"<p>Use the template <a href=\"/courses/1/files/901/download\">Lab4.docx</a>. Data: <a href=\"https://files.test/x?verifier=abc\">here</a></p>",
            "rubric":[{"id":"r1","description":"Analysis","points":10.0,"long_description":"<p>Explains results</p>"}]
        })),
        ("GET", "/api/v1/courses/1/assignments/101/submissions/self") => ok(json!({"attempt":f.attempts,"workflow_state":if f.attempts > 0 {"submitted"} else {"unsubmitted"},"submission_comments":[{"author_name":"Ms. Lee","comment":"Nice start","created_at":at(-30)}],"rubric_assessment":{}})),
        ("GET", p) if p.starts_with("/api/v1/courses/") && p.ends_with("/assignment_groups") => ok(json!([{"id":"11","name":"Labs","group_weight":40.0}])),
        ("GET", p) if p.starts_with("/api/v1/courses/") && p.ends_with("/assignments") => {
            let course = p.split('/').nth(4).unwrap_or("");
            ok(Value::Array(assignments(&*f).into_iter().filter(|a| a["course"] == course).collect()))
        }
        ("GET", p) if p.ends_with("/files") || p.ends_with("/pages") => ok(json!([])),
        _ => (404, r#"{"errors":[{"message":"not found"}]}"#.into(), String::new()),
    }
}
