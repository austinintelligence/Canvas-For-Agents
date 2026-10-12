#![allow(clippy::style,clippy::complexity,clippy::type_complexity,clippy::possible_missing_else)]
mod db;mod net;mod sec;mod txt;mod ui;
use clap::{Args,Parser,Subcommand};use jiff::{Timestamp as Ts,tz::TimeZone as Tz};use std::path::PathBuf as P;
#[derive(Clone,Copy,Debug,PartialEq)]pub enum K{Us,Ar,Ai,Nf,Am,Un,Rl,Pd,Nb,Wd,Pi,Su,In}
const KT:[(&str,i32);13]=[("usage",2),("auth_required",3),("auth_invalid",3),("not_found",4),("ambiguous",4),("unavailable",5),("rate_limited",6),("permission_denied",7),("network_blocked",7),("writes_disabled",7),("plan_invalid",8),("state_uncertain",9),("internal",1)];
impl K{pub fn n(self)->&'static str{KT[self as usize].0}pub fn x(self)->i32{KT[self as usize].1}pub fn r(self)->bool{matches!(self,K::Un|K::Rl)}}
#[derive(Debug)]pub struct E{pub k:K,pub m:String,pub f:Option<String>,pub c:Vec<String>}
pub type R<T>=Result<T,E>;
pub fn e(k:K,m:impl Into<String>)->E{E{k,m:m.into(),f:None,c:vec![]}}
impl E{pub fn fx(mut self,f:impl Into<String>)->E{self.f=Some(f.into());self}}
pub fn us(m:impl Into<String>)->E{e(K::Us,m).fx("See `canvas guide` or `canvas <cmd> --help`.")}
pub fn nf(m:impl Into<String>)->E{e(K::Nf,m)}
pub fn it(m:impl Into<String>)->E{e(K::In,m)}
pub fn ar(m:impl Into<String>)->E{e(K::Ar,m).fx("User runs `canvas auth setup` in their own terminal. Never paste tokens in chat.")}
pub fn uc(m:impl Into<String>)->E{e(K::Su,m).fx("Do NOT retry. Check with `canvas show <ref>`, tell the user.")}
impl From<std::io::Error>for E{fn from(x:std::io::Error)->E{it(format!("file error: {x}"))}}
impl From<serde_json::Error>for E{fn from(x:serde_json::Error)->E{it(format!("data error: {x}"))}}
pub fn rh(n:usize)->String{let mut b=vec![0u8;n];getrandom::fill(&mut b).expect("no OS randomness");hx(&b)}
fn hx(b:&[u8])->String{b.iter().map(|b|format!("{b:02x}")).collect()}
pub fn sh(b:&[u8])->String{use sha2::Digest;hx(&sha2::Sha256::digest(b))}
pub fn now()->Ts{Ts::now()}
pub fn ns()->i64{now().as_second()}
pub fn pt(r:&str)->Option<Ts>{r.parse().ok()}
pub fn tz(n:Option<&str>)->Tz{n.and_then(|n|Tz::get(n).ok()).unwrap_or_else(Tz::system)}
pub fn sw(t:Ts,z:&Tz)->String{t.to_zoned(z.clone()).strftime("%a %m/%d %H:%M").to_string()}
pub fn sd(t:Ts,z:&Tz)->String{t.to_zoned(z.clone()).strftime("%m/%d").to_string()}
pub fn ag(s:i64)->String{let s=s.max(0);match s{0..=59=>format!("{s}s"),60..=3599=>format!("{}m",s/60),3600..=172799=>format!("{}h",s/3600),_=>format!("{}d",s/86400)}}
pub fn pd(r:&str)->Option<i64>{let r=r.trim();let(n,u)=r.split_at(r.find(|c:char|!c.is_ascii_digit()).unwrap_or(r.len()));Some(n.parse::<i64>().ok()?*match u{""|"s"=>1,"m"=>60,"h"=>3600,"d"=>86400,"w"=>604800,_=>return None})}
pub fn fnum(v:f64)->String{if(v-v.round()).abs()<0.005{format!("{}",v.round() as i64)}else{format!("{v:.2}").trim_end_matches('0').into()}}
#[derive(Parser)]#[command(name="canvas",version,about="Student Canvas LMS for AI agents. Start: `canvas brief`.",disable_help_subcommand=true)]
struct Cli{#[command(subcommand)]c:C,#[command(flatten)]g:G}
#[derive(Args,Clone)]pub struct G{
/// text (default), json, tsv
#[arg(long,global=true,value_enum,env="CANVAS_FORMAT",default_value="text")]pub format:ui::F,
/// = --format json
#[arg(long,global=true)]pub json:bool,
/// Keep only these row fields (e.g. ref,title,due)
#[arg(long,global=true,value_delimiter=',')]pub fields:Vec<String>,
/// Saved data only; never call Canvas
#[arg(long,global=true,conflicts_with_all=["fresh","max_age"])]pub offline:bool,
/// Refresh all needed data now
#[arg(long,global=true)]pub fresh:bool,
/// Refresh data older than this (30s, 10m, 2h)
#[arg(long,global=true)]pub max_age:Option<String>,
/// Profile (default: CANVAS_PROFILE or saved default)
#[arg(long,global=true)]pub profile:Option<String>,
/// Max text output bytes
#[arg(long,global=true,default_value_t=8000)]pub budget:usize}
#[derive(Args,Clone,Default)]pub struct T{
/// Text to send
#[arg(long)]pub text:Option<String>,
/// Read text from file (`-` = stdin)
#[arg(long)]pub text_file:Option<P>}
#[derive(Subcommand)]enum C{
/// Now: due soon, missing, new grades/changes, announcements, grades
Brief{
/// Days ahead
#[arg(long,default_value_t=7)]days:i64,
/// Only this course
#[arg(long)]course:Option<String>,
/// Whose "since last check" (e.g. morning)
#[arg(long,default_value="default")]consumer:String,
/// Show new changes without marking seen
#[arg(long)]peek:bool,
/// Print only this when nothing is new (e.g. NO_REPLY)
#[arg(long,value_name="MARKER")]quiet_unless_new:Option<String>},
/// Unfinished work by due date (--missing, --all, --by-day)
Due{
/// Days ahead (default 7)
#[arg(long)]days:Option<i64>,
/// Start: YYYY-MM-DD, today, tomorrow
#[arg(long)]from:Option<String>,
/// End (inclusive)
#[arg(long)]to:Option<String>,
/// Missing/overdue only
#[arg(long)]missing:bool,
/// Include submitted/graded (with --missing: pre-term too)
#[arg(long)]all:bool,
/// Group by day
#[arg(long)]by_day:bool,#[arg(long)]course:Option<String>,#[arg(long,default_value_t=30)]limit:usize},
/// Course grades, or one course: groups, graded, left
Grades{
/// Code, nickname, name, or c123
course:Option<String>},
/// Changes since this consumer's last check
Changes{#[arg(long,default_value="default")]consumer:String,
/// Don't mark seen
#[arg(long)]peek:bool,#[arg(long)]course:Option<String>},
/// Items in detail: a123 d7 n8 q5 f9 p45:slug v3 or links
Show{#[arg(required=true)]refs:Vec<String>,
/// Everything to do the work: instructions, rubric, feedback, links
#[arg(long)]full:bool},
/// Search assignments, announcements, files, pages, courses
Find{#[arg(required=true)]query:Vec<String>,
/// assignment,quiz,discussion,announcement,file,page,course
#[arg(long,value_delimiter=',')]kind:Vec<String>,#[arg(long)]course:Option<String>,#[arg(long,default_value_t=20)]limit:usize},
/// Download files into a folder (never overwrites)
Get{#[arg(required=true)]refs:Vec<String>,
/// Folder inside the current one
#[arg(long,default_value=".")]to:P},
/// One course; --syllabus, --modules
Course{course:String,#[arg(long)]modules:bool,#[arg(long)]syllabus:bool},
/// Refresh the snapshot (hooks, cron)
Sync{
/// Only if older than this (e.g. 15m)
#[arg(long)]if_stale:Option<String>,#[arg(long)]quiet:bool},
/// Read-only API: GET /api/v1/... or `graphql` (no mutations)
Api{
/// /api/v1/... path or `graphql`
path:String,
/// key=value (repeatable)
#[arg(long="param",value_name="KEY=VALUE")]params:Vec<String>,
/// GraphQL text or @file
#[arg(long)]query:Option<String>},
/// Preview a change (submit comment reply message done undone note); changes nothing
Prepare{#[command(subcommand)]op:Op},
/// Apply an approved preview: `canvas commit <token> '<summary>'`
Commit{token:String,summary:String},
/// Changes this tool made (audit log)
History{#[arg(long,default_value_t=20)]limit:usize},
/// Sign in / profiles (user's own terminal)
Auth{#[command(subcommand)]c:Au},
/// Course nicknames, write switch
Config{#[command(subcommand)]c:Cf},
/// Install the skill for claude|codex|openclaw|all (+Codex rules)
Integrate{host:String,
/// Show, don't write
#[arg(long)]dry_run:bool,
/// Uninstall
#[arg(long)]remove:bool},
/// Agent docs: overview refs output errors writes recipes
Guide{topic:Option<String>},
/// Diagnose credentials, network, sandbox, cache
Doctor}
#[derive(Subcommand)]pub enum Op{
/// Submit: one of --text/--text-file, --url, --file
Submit{target:String,#[command(flatten)]t:T,#[arg(long)]url:Option<String>,#[arg(long)]file:Option<P>},
/// Comment on your submission
Comment{target:String,#[command(flatten)]t:T},
/// Reply to a discussion (d-ref or graded a-ref)
Reply{target:String,#[command(flatten)]t:T},
/// Inbox message: --to teachers:<course> or user id
Message{#[arg(long,required=true)]to:Vec<String>,#[arg(long)]subject:String,#[command(flatten)]t:T,#[arg(long)]course:Option<String>},
/// Mark done in planner (private)
Done{target:String},
/// Mark not done
Undone{target:String},
/// Personal planner note
Note{#[arg(long)]date:String,#[arg(long)]title:String,#[command(flatten)]t:T,#[arg(long)]course:Option<String>}}
#[derive(Subcommand)]pub enum Au{
/// Private local page for address + token
Setup{#[arg(long)]profile:Option<String>,
/// Print link, don't open browser
#[arg(long)]no_open:bool},
/// Hidden prompt, or token on stdin
Login{#[arg(long)]profile:Option<String>,#[arg(long)]url:String},Status,List,Use{profile:String},Logout{profile:Option<String>}}
#[derive(Subcommand)]pub enum Cf{
/// `canvas config alias bio "AP Biology"`
Alias{name:String,course:String},Unalias{name:String},
/// Allow/forbid Canvas writes (on: user at a terminal)
Writes{#[arg(value_parser=["on","off"])]state:String},Show}
fn main(){std::process::exit(run())}
fn run()->i32{let c=match Cli::try_parse(){Ok(c)=>c,Err(x)=>{let _=x.print();return if x.use_stderr(){2}else{0}}};let f=if c.g.json{ui::F::Json}else{c.g.format};
// A preview the user approves is never cut by the budget.
let o=ui::O{f,fl:c.g.fields.clone(),b:if matches!(c.c,C::Prepare{..}){usize::MAX}else{c.g.budget.max(500)}};
match go(c,&o){Ok(s)=>{print!("{s}");0}Err(x)=>{print!("{}",ui::re(&x,f));if f==ui::F::Json{println!()}x.k.x()}}}
fn go(c:Cli,o:&ui::O)->R<String>{use db::Fr;let g=c.g;let fr=if g.offline{Fr::Off}else if g.fresh{Fr::Force}else if let Some(a)=&g.max_age{Fr::Max(pd(a).ok_or_else(||us("--max-age takes 30s, 10m, 2h"))?)}else{Fr::Def};let pf=g.profile.as_deref();
let r=|v:ui::V|match &v.mk{Some(m)=>format!("{m}\n"),None=>{let mut t=ui::rn(&v,o);if !t.ends_with('\n'){t.push('\n')}t}};let cx=||->R<db::Cx>{Ok(db::Cx::new(sec::la(pf)?,fr))};
match c.c{C::Auth{c}=>sec::auth(c),C::Integrate{host,dry_run,remove}=>ui::integ(&host,dry_run,remove),C::Guide{topic}=>ui::guide(topic.as_deref()),C::Doctor=>ui::doctor(sec::la(pf).ok().as_ref(),g.offline).map(r),C::Config{c}=>ui::config(c,&sec::la(pf)?),
C::Brief{days,course,consumer,peek,quiet_unless_new}=>ui::brief(&mut cx()?,days.clamp(1,60),course,&consumer,peek,quiet_unless_new).map(r),
C::Due{days,from,to,missing,all,by_day,course,limit}=>ui::due(&mut cx()?,days,from,to,missing,all,by_day,course,limit).map(r),
C::Grades{course}=>ui::grades(&mut cx()?,course).map(r),C::Changes{consumer,peek,course}=>ui::changes(&mut cx()?,&consumer,peek,course).map(r),
C::Show{refs,full}=>ui::show(&mut cx()?,&refs,full).map(r),C::Find{query,kind,course,limit}=>ui::find(&mut cx()?,&query.join(" "),kind,course,limit).map(r),
C::Get{refs,to}=>ui::get(&mut cx()?,&refs,&to).map(r),C::Course{course,modules,syllabus}=>ui::course(&mut cx()?,&course,modules,syllabus).map(r),
C::Sync{if_stale,quiet}=>{let v=ui::sync(&mut cx()?,if_stale)?;Ok(if quiet{String::new()}else{r(v)})}
C::Api{path,params,query}=>ui::api(&mut cx()?,&path,&params,query),C::Prepare{op}=>net::prepare(&mut cx()?,op).map(r),C::Commit{token,summary}=>net::commit(&mut cx()?,&token,&summary).map(r),C::History{limit}=>net::history(&cx()?,limit).map(r)}}
#[cfg(test)]mod t{use super::*;#[test]fn base(){assert_eq!((K::Ar.x(),K::Su.x(),K::Su.r(),K::Pi.r(),K::Rl.r()),(3,9,false,false,true));assert_eq!((pd("15m"),pd("2d"),pd("0"),pd("x")),(Some(900),Some(172800),Some(0),None));assert_eq!((ag(40),ag(7200),fnum(24.98),fnum(25.0)),("40s".into(),"2h".into(),"24.98".into(),"25".into()))}}
