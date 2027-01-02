// Compile an isolated copy with one selectable fault per design rule. Never
// change the checkout, driver inputs, observations or positive build.
import { spawnSync } from "node:child_process";
import { mkdirSync, readFileSync, readdirSync, writeFileSync, existsSync } from "node:fs";
import { resolve, dirname } from "node:path";

const files = {
  input: "crates/onod/src/delivery/input.rs",
  held: "crates/onod/src/delivery/held.rs",
  mod: "crates/onod/src/delivery/mod.rs",
  parts: "crates/onod/src/delivery/parts.rs",
  status: "crates/onod/src/delivery/status.rs",
  log: "crates/onod/src/log/mod.rs",
  line: "crates/onod/src/log/line.rs",
  opens: "crates/onod/src/opens.rs",
  restartNotes: "crates/onod/src/restart_notes.rs",
  names: "crates/onod/src/names.rs",
  rest: "crates/onod/src/delivery/rest.rs",
  background: "crates/onod/src/background.rs",
  tie: "crates/onod/src/delivery/background.rs",
  caller: "crates/onod/src/caller.rs",
  ipc: "crates/onod/src/ipc.rs",
  admin: "crates/onod/src/admin.rs",
  decision: "crates/onod/src/decision.rs",
  deciding: "crates/onod/src/engine/deciding.rs",
  adoption: "crates/onod/src/engine/adoption.rs",
  daemon: "crates/onod/src/daemon.rs",
  connection: "crates/onod/src/worker/connection.rs",
  wire: "crates/onod/src/worker/wire.rs",
  worker: "crates/onod/src/worker/mod.rs",
  engine: "crates/onod/src/engine.rs",
  link: "crates/onod/src/link.rs",
  agy: "crates/ono-harnesses/src/agy.rs",
  control: "crates/ono-rex/src/control.rs",
  prompt: "crates/ono/src/settle/prompt.rs",
  // The status table that onod asks about turns and the gate.
  report: "crates/onod/src/restarted.rs",
  saying: "crates/onod/src/report.rs",
  reported: "crates/onod/src/delivery/report.rs",
  reporting: "crates/onod/src/engine/reporting.rs",
  outgoing: "crates/onod/src/worker/outgoing.rs",
  table: "crates/ono-harnesses/src/status.rs",
  kinds: "crates/ono-harnesses/src/lib.rs",
  claude: "crates/ono-harnesses/src/claude.rs",
  context: "crates/ono-harnesses/src/context.rs",
  tool: "crates/ono-harnesses/src/report.rs",
  tab: "crates/ono-harnesses/src/history/tab.rs",
  parked: "crates/ono-harnesses/src/parked.rs",
  clean: "crates/onod/src/delivery/clean_stop.rs",
  park: "crates/onod/src/park.rs",
  parking: "crates/onod/src/engine/parking.rs",
  // What an agent reads of its project's tasks.
  handoff: "crates/onod/src/handoff.rs",
  inbox: "crates/onod/src/handoff/inbox.rs",
  records: "crates/onod/src/handoff/records.rs",
  codex: "crates/ono-harnesses/src/codex.rs",
  writer: "crates/onod/src/handoff/writer.rs",
  signs: "crates/ono-harnesses/src/handoff.rs",
  handoffView: "crates/onod/src/handoff/view.rs",
  handoffProject: "crates/onod/src/handoff/project.rs",
  adapter: "crates/onod/src/handoff/adapter.rs",
  program: "crates/onod/src/handoff/adapter/program.rs",
  // "ono handoff adapter".
  handoffCommand: "crates/ono/src/handoff.rs",
  // What an administrator runs for it.
  asRoot: "crates/ono/src/admin.rs",
  offer: "crates/ono-handoff/src/offer.rs",
  handoffAnswers: "crates/ono-handoff/src/adapter.rs",
  handoffFacts: "crates/ono-handoff/src/facts.rs",
  handoffRecord: "crates/ono-handoff/src/record.rs",
  inboxCalls: "crates/onod/src/daemon/inbox.rs",
  mcp: "crates/ono/src/mcp_server.rs",
  mcpInbox: "crates/ono/src/mcp_server/inbox.rs",
  handoffHistory: "crates/ono-handoff/src/history.rs",
  staging: "crates/ono-handoff/src/git/inbox.rs",
  handoffGit: "crates/ono-handoff/src/git.rs",
  handoffStore: "crates/ono-handoff/src/store.rs",
  handoffPending: "crates/ono-handoff/src/pending.rs",
};
// [module, unique expression, replacement]
const rules = {
  // RFD 0020 §6, passive restart-note storage.
  restart_note_memory_only: ["restartNotes", "fs::rename(&self.pending, &self.published)?;", "fs::remove_file(&self.pending)?;"],
  restart_note_loses_origin: ["restartNotes", "pub project: String,\n    pub shown_roles: BTreeSet<String>,", "#[serde(skip)]\n    pub project: String,\n    pub shown_roles: BTreeSet<String>,"],
  restart_note_loses_request: ["restartNotes", "pub request: u64,", "#[serde(skip)]\n    pub request: u64,"],
  restart_note_settles_pending: ["restartNotes", ".map(|file| file.snapshot)", ".map(|mut file| { for note in file.snapshot.notes.values_mut() { if note.progress.close == CloseStatus::Pending && note.progress.warned_at_unix_ms.is_some() { note.progress.close = CloseStatus::Refused; } } file.snapshot })"],
  restart_note_overwrites_before_commit: ["restartNotes", "let pending = published.with_extension(\"pending\");", "let pending = published.clone();"],
  restart_note_loses_project_credit: ["restartNotes", ".map(|file| file.snapshot)", ".map(|mut file| { for note in file.snapshot.notes.values_mut() { if note.progress.work_told.len() > 1 { note.progress.work_told.pop_last(); } } file.snapshot })"],
  // RFD 0018 §4, role-change protocol (crates/onod/drive/role-change.spock and crates/ono/drive/role-change-mcp.spock).
  tab_before_hello: ["daemon", `    if !wait_for_hello(shared, waiting)? || shared.worker_clock.now() >= until {
        if gone(stream) {
            return Ok(());
        }
        return ipc::send(
            stream,
            &Response::Error {
                message: "the time for this call was over".into(),
            },
        );
    }
    let reader = shared.engine()?.reader(caller);`, `    let reader = shared.engine()?.reader(caller);
    if reader.is_ok() && (!wait_for_hello(shared, waiting)? || shared.worker_clock.now() >= until) {
        if gone(stream) {
            return Ok(());
        }
        return ipc::send(
            stream,
            &Response::Error {
                message: "the time for this call was over".into(),
            },
        );
    }`],
  skips_tab_wait: ["daemon", "    let until = shared.worker_clock.now() + WORKER_ANSWERS;\n    wait_for_tab(shared, caller)?;", "    let until = shared.worker_clock.now() + WORKER_ANSWERS;"],
  poses_for_nobody: ["daemon", "    let request = match change(shared, |engine| {\n        if gone(stream) {", "    let request = match change(shared, |engine| {\n        if false && gone(stream) {"],
  timeout_is_refusal: ["daemon", "        Question::RoleChange { .. } => ipc::ROLE_UNCERTAIN,", "        Question::RoleChange { .. } => \"the time for this call was over\","],
  forgets_nothing: ["daemon", "    shared.engine()?.forget_question(&request);", "    let _ = &request;"],
  missing_error_is_done: ["wire", "        #[serde(deserialize_with = \"Option::deserialize\")]\n        error: Option<String>,", "        #[serde(default)]\n        error: Option<String>,"],
  missing_error_is_refusal: ["connection", "                Err(error) => {\n                    // Without its text, which can be somebody's prompt.", "                Err(error) => {\n                    if let Ok(v) = serde_json::from_str::<serde_json::Value>(text)\n                        && v.get(\"type\").and_then(|t| t.as_str()) == Some(\"role_change_result\")\n                        && v.get(\"error\").is_none()\n                        && let Some(req) = v.get(\"request\").and_then(|r| r.as_str())\n                    {\n                        return orders.send(Heard::Message(Box::new(WorkerMessage::RoleChangeResult { request: req.to_owned(), error: Some(\"missing error\".into()) }))).map_err(|_| End::Stopping);\n                    }\n                    // Without its text, which can be somebody's prompt."],
  lost_is_refusal: ["deciding", "                    Question::RoleChange { .. } => crate::ipc::ROLE_UNCERTAIN,", "                    Question::RoleChange { .. } => \"onod is not connected to a worker\","],
  replays: ["deciding", "        for posed in self.questions.posed.values_mut() {\n            posed.told.get_or_insert_with(|| {", "        for posed in self.questions.posed.values_mut() {\n            if matches!(posed.question, Question::RoleChange { .. }) { posed.is_sent = false; continue; }\n            posed.told.get_or_insert_with(|| {"],
  sends_twice: ["deciding", "            .map(|(request, posed)| {\n                posed.is_sent = true;", "            .map(|(request, posed)| {\n                if !matches!(posed.question, Question::RoleChange { .. }) { posed.is_sent = true; }"],
  keeps_features: ["deciding", "        self.questions.takes_role_changes = false;", "        let _ = self.questions.takes_role_changes;"],
  reuses_request: ["deciding", "        if let Some(posed) = self.questions.posed.get_mut(request) {", "        if let Some(posed) = self.questions.posed.values_mut().next() {"],
  inbox_is_enough: ["connection", "engine.worker_takes_role_changes(features.iter().any(|f| f == \"role_changes\"));", "engine.worker_takes_role_changes(features.iter().any(|f| f == \"role_changes\" || f == \"inbox\"));"],
  needs_inbox: ["connection", "engine.worker_takes_role_changes(features.iter().any(|f| f == \"role_changes\"));", "engine.worker_takes_role_changes(features.iter().any(|f| f == \"role_changes\") && features.iter().any(|f| f == \"inbox\"));"],
  asks_for_strangers: ["handoff", "    if !session.is_managed() {\n        return Err(Refused::NotAdopted);\n    }", "    if false && !session.is_managed() {\n        return Err(Refused::NotAdopted);\n    }"],
  cancel_stays_open: ["mcp", "            let _ = stream.shutdown(Shutdown::Both);\n        }\n    }", "            let _ = stream;\n        }\n    }"],
  unknown_is_refusal: ["mcp", "            Ok(Some(Response::Error { message })) if changing || writing => Err(message),", "            Ok(Some(Response::Error { message })) if writing => Err(message),"],
  hangup_is_refusal: ["mcp", "            _ if changing => Err(ipc::ROLE_UNCERTAIN.into()),", "            Ok(Some(_)) if changing => Err(ipc::ROLE_UNCERTAIN.into()),"],
  retries_after_hangup: ["mcp", "        let answer = exchange();", "        let mut answer = exchange();\n        if changing && matches!(answer, Ok(None) | Err(_)) {\n            if let Ok(retry) = UnixStream::connect(&self.socket) {\n                let _ = ipc::send(&retry, request);\n                answer = Receiver::new(&retry).receive();\n            }\n        }"],
  // Receipt replay on tab-ready requests.
  a_paste_never_repeats_ready: ["mod", "s.gate && !s.held_for_restart", "!r.typed && s.gate"],
  a_held_tab_repeats_ready: ["mod", "s.gate && !s.held_for_restart", "true"],
  // RFD 0016 §9. Host commitments, recovery and launch.
  waits_for_features: ["inboxCalls","wait_for_hello(shared, waiting)? && waiting()","waiting()"],
  keeps_offline_sign: ["inboxCalls","Ok(_) if !engine.records_available() => {","Ok(_) if !engine.records_available() => { let _ = engine.writer(caller, sign)?;"],
  keeps_unassigned_sign: ["inboxCalls","Err(why) => Err(why.to_string()),","Err(why) => { let _ = engine.writer(caller, sign)?; Err(why.to_string()) },"],
  rejects_foreign_session: ["writer","session: tab.into(),","session: \"other\".into(),"],
  rejects_wrong_tool: ["inboxCalls","sign.tool != ono_harnesses::handoff::Tool::Record","false"],
  status_needs_heads: ["daemon","if ono.verifies {\n                    handoff::records::status","if false {\n                    handoff::records::status"],
  pending_needs_heads: ["daemon","if ono.verifies {\n                    handoff::records::pending","if false {\n                    handoff::records::pending"],
  codex_handoff_launch: ["engine","reporter: if open.harness == Harness::Codex","reporter: if false"],
  fresh_deadline: ["inboxCalls","ask_worker(shared, stream, question, Some(until), None)","ask_worker(shared, stream, question, None, None)"],
  bound_hello: ["inboxCalls","let waiting = || shared.worker_clock.now() < until && !gone(stream);","let waiting = || !gone(stream);"],
  record_probe: ["mcp","if status.records)","if status.inbox)"],
  record_uncertain: ["mcp","Err(handoff::inbox::UNCERTAIN.into())","Err(\"Nothing sent\".into())"],
  record_nullable: ["mcpInbox","\"claimed\":{\"oneOf\":[revision,{\"type\":\"null\"}]}","\"claimed\":revision"],
  keeps_turn_during_lookup: ["handoff","adapter.end();\n    if let Some(git) = entries {\n        said.offers(&whole, git, ono)?;\n    }","if let Some(git) = entries { said.offers(&whole, git, ono)?; } adapter.end();"],
  drops_disclosed: ["handoffHistory","return Some(PublishError::LostStart(lost.id.clone()));","return None;"],
  removes_late_mark: ["handoffHistory","return Some(PublishError::ChangedStart(changed.id.clone()));","if changed.late.is_some() && now.iter().any(|s|s.id == changed.id && s.late.is_none()) { return None; } return Some(PublishError::ChangedStart(changed.id.clone()));"],
  adds_late_mark: ["handoffHistory","return Some(PublishError::ChangedStart(changed.id.clone()));","if changed.late.is_none() { return None; } return Some(PublishError::ChangedStart(changed.id.clone()));"],
  revises_claim: ["handoffHistory","return Some(PublishError::ChangedStart(changed.id.clone()));","if changed.late.as_ref().is_some_and(|m|m.claimed.is_some()) {return None;} return Some(PublishError::ChangedStart(changed.id.clone()));"],
  displaces_late_start: ["handoffHistory","return Some(PublishError::MovedStart(moved.id.clone()));","return None;"],
  backdates_ordinary: ["handoffHistory","start.against != revision && !has_id(before, start)","start.late.is_some() && start.against != revision && !has_id(before, start)"],
  backdates_mark: ["handoffHistory","start.against != revision && !has_id(before, start)","start.late.is_none() && start.against != revision && !has_id(before, start)"],
  repeats_attempt: ["handoffRecord","other.id == start.id || other.how == start.how","other.id == start.id"],
  orders_claims: ["handoffHistory","let has_id = |starts: &[Start]","if let Some(new) = now.get(before.len()) && let Some(n) = new.late.as_ref().and_then(|m|m.claimed) && before.iter().any(|s|s.against>n) { return Some(PublishError::LateStart(new.id.clone())); } let has_id = |starts: &[Start]"],
  forgets_parent_damage: ["handoffGit","return Err(trouble(failure, before(newest_first.last())));","return Err(Trouble::Nothing);"],
  hides_all_late_marks: ["handoffView","late: start.late.clone(),","late: None,"],
  reports_claim_as_known: ["handoffView","late: start.late.clone(),","late: start.late.clone().filter(|m|m.claimed.is_none()),"],
  guesses_claim: ["handoffView","late: start.late.clone(),","late: start.late.as_ref().map(|m|ono_handoff::record::Late{claimed:m.claimed.or(Some(start.against))}),"],
  credits_claim: ["handoffStore","return Err(NoOffer::Late);","if let Some(n) = start.late.as_ref().and_then(|m|m.claimed) { return self.at(n).ok_or(NoOffer::NoRevision).and_then(offer::named_by); } return Err(NoOffer::Late);"],
  credits_proof: ["handoffView","offer: match whole.offer_behind(start) {","offer: match if work == WorkState::Begun {let mut s=start.clone();s.late=None;whole.offer_behind(&s)} else {whole.offer_behind(start)} {"],
  hides_ordinary_offer: ["handoffStore","if start.late.is_some() {","if self.latest.record.contents().starts.iter().any(|s|s.late.is_some()) {"],
  two_offers_taken: ["offer","if offers.next().is_some() {","if false {"],
  releases_late_start: ["handoffFacts","if !has_answered || !is_clear(start, &state, &evidence, is_over) {","if start.late.is_none() && (!has_answered || !is_clear(start, &state, &evidence, is_over)) {"],
  holds_late_forever: ["handoffFacts","if !has_answered || !is_clear(start, &state, &evidence, is_over) {","if start.late.is_some() || !has_answered || !is_clear(start, &state, &evidence, is_over) {"],
  stale_project_decision: ["handoffPending","WorkFact::Open if work.is_since(now) => State::Open(latest.tip),","WorkFact::Open if work.is_since(now) => continue,"],
  drops_wake_only_task: ["records","known.iter().map(|wake|","known.iter().take(0).map(|wake|"],
  claim_of_current_revision: ["handoffRecord","claimed >= start.against","claimed > start.against"],
  late_start_needs_offer: ["records","&& s.late.is_none()",""],
  mix_hides_ordinary_start: ["records","&& s.late.is_none()","&& false"],
  old_starts_rechecked: ["records","s.against == record.revision() && s.late.is_none()","s.late.is_none()"],
  calls_loss_a_refusal: ["records","{why}. Commit uncertain. Retry this exact request.","{why}. Refused for now."],
  restages_intact: ["staging","Ok(found) if &found == request => return Ok(digest),","Ok(found) if &found == request => {},"],
  reuses_damage: ["staging","copy: copy_number()?,","copy: 0,"],
  commit_before_stage: ["records","store.stage(&request).map_err(|e| e.to_string())?","Digest::of(b\"unstaged\")"],
  ignores_unpublished_head: ["records","recover(store, task, &history, head)?;","return Err(Trouble::Lost { known: Revision::FIRST, readable: None }.into());"],
  loses_second_refusal: ["records","Untold::Refused(why) => Self::Access(why),","Untold::Refused(why) => Self::Task(Trouble::Unavailable(why.to_string())),"],
  rewinds_on_late_finish: ["handoffGit","Verdict::Published(receipt) => return Ok(receipt),","Verdict::Published(receipt) => { let _ = self.git.run(&[\"update-ref\", &ref_of(&request.task), receipt.tip.position.as_str()], b\"\"); return Ok(receipt); }"],
  trusts_missing_request: ["records","let request = store.staged(&digest).map_err","if store.staged(&digest).is_err() { return Ok(()); } let request = store.staged(&digest).map_err"],
  skips_two_lost_revisions: ["records","readable.map_or(0, Revision::get) + 1 != head.revision","false"],
  compares_only_record: ["records","&& op.as_str() == head.operation",""],
  trusts_store_ahead: ["records","if matches_head(&history, found.tasks.get(name))","if !found.tasks.contains_key(name) || matches_head(&history, found.tasks.get(name))"],
  no_second_look: ["records","if local > head.map_or(0, |h| h.revision) {","if false {"],
  replays_as_new_record: ["records","Verdict::Published(done) => return Ok(receipt(done, &request.next)),","Verdict::Published(_) => return Err(\"stale\".into()),"],
  shares_record_receipt: ["records","&(&found.session, proposal.operation)","&proposal.operation"],
  no_record_retry: ["records","InboxAnswer::Changed => continue,","InboxAnswer::Changed => return Err(\"stale\".into()),"],
  calls_busy_store_held: ["records","if let Err(Trouble::Unavailable(why)) = &result {","if let Err(Trouble::Unavailable(why)) = &result && false {"],
  receipt_before_publish: ["records","let done = finish(store, &request).map_err(|why| why.to_string())?;","let done = match finish(store, &request) { Ok(done) => done, Err(_) => Receipt { task: request.task.clone(), operation: request.operation.clone(), tip: Tip { record: Digest::of(&record.to_stored()?), revision: record.revision(), position: \"0000000000000000000000000000000000000000\".try_into().map_err(|_| \"no name\")? } } };"],
  accepts_bad_reference: ["records","Err(NoOffer::None) => None,","Err(NoOffer::None | NoOffer::Misnamed) => None,"],
  credits_late_start: ["handoffStore","if start.late.is_some() {","if false {"],
  ignores_offer_damage: ["handoffProject","Err(ono_handoff::store::Trouble::Nothing) => ContentFact::Missing,","Err(ono_handoff::store::Trouble::Nothing) => ContentFact::Matches,"],
  omits_head_only_task: ["records","listed.extend(found.tasks.keys().cloned()","listed.extend(found.tasks.keys().take(0).cloned()"],
  no_claude_vouch: ["tool",'"args": ["hook", "--harness", "claude", "--event", "PreToolUse"],','"args": ["hook", "--harness", "claude", "--event", "PostToolUse"],'],
  no_codex_socket: ["codex","env_vars=[\"ONO_SOCKET\"]","env_vars=[]"],
  records_without_capability: ["records"," && features.iter().any(|name| name == \"records\")",""],
  keeps_the_abandoned_assignment: ["parts", "s.forget_injected();", "() ;"],
  agy_trusts_abandoned_steps: ["agy", "step.step_index >= index", "false"],
  // RFD 0017, host side of the role inbox.
  one_bad_task_loses_the_list: ["inbox", "entries.iter().any(|e| e[\"damaged\"] == true)", "true"],
  forgets_newer_offer: ["inbox", "InboxStatus::Accepted | InboxStatus::Returned", "InboxStatus::Accepted"],
  closed_task_waits: ["inbox", "active && task.accepted", "task.accepted"],
  store_failure_hides_tasks: ["inbox", "let available = store.as_ref().ok().copied();", "let available = Some(store.clone()?);"],
  trusts_another_receipt: ["inbox", "found == digest.as_str() && position > 0", "position > 0"],
  trusts_local_entries: ["inbox", "\"verified\": false", "\"verified\": true"],
  reads_local_orphan: ["inbox", "Some(InboxAnswer::Snapshot { tasks }) => {", "Some(InboxAnswer::Snapshot { tasks }) => { if tasks.is_empty() {return local(store?,project,read);}"],
  hides_damage: ["inbox", "value[\"damaged\"] = json!(true);", "value[\"damaged\"] = json!(false);"],
  reads_foreign_refs: ["inbox", "None => local(store?, project, read),", "None => local(store?, &ProjectId::try_from(\"forecast\").unwrap(), read),"],
  falls_back_on_refusal: ["inbox", "Some(InboxAnswer::Refused { reason }) => Err(reason),", "Some(InboxAnswer::Refused { .. }) => local(store?, project, read),"],
  skips_intact_entry: ["inbox", "value[\"text\"] = json!(entry.request().text);", "value[\"text\"] = Value::Null;"],
  asks_before_storing: ["inbox", "let digest = store.store_entry(entry).map_err(|why| why.to_string())?;", "let digest = entry.digest().unwrap();"],
  commits_without_storage: ["inbox", "let digest = store.store_entry(entry).map_err(|why| why.to_string())?;", "let digest = store.store_entry(entry).unwrap_or_else(|_| entry.digest().unwrap());"],
  skips_repair: ["inbox", "let digest = store.store_entry(entry).map_err(|why| why.to_string())?;", "let digest = entry.digest().unwrap(); if matches!(store.entry(&request.project,&digest),Err(ono_handoff::store::Trouble::Nothing)) {store.store_entry(entry).map_err(|e|e.to_string())?;}"],
  forgets_vouched_tool: ["inbox", "if tool != writer.tool {", "if false {"],
  sends_to_old_worker: ["inbox", "features.iter().any(|name| name == \"inbox\")", "!features.is_empty()"],
  sends_to_old_daemon: ["inbox", "if status.inbox", "if true"],
  forwards_entry_text: ["inbox", "first: writer.first,", "first: request.text.clone(),"],
  // The writing caller of specs/handoff-callers.spock.
  takes_the_mark_from_arguments: ["signs", "let meta = self.meta.as_ref()?;", "let supplied: BTreeMap<String, Value> = serde_json::from_value(self.arguments.clone()).unwrap_or_default(); let meta = self.meta.as_ref().unwrap_or(&supplied);"],
  assumes_user_without_source: ["signs", "turn.get(\"thread_source\")?.as_str()? == \"user\"", "turn.get(\"thread_source\").is_none_or(|source| source == \"user\")"],
  falls_back_to_session_id: ["signs", "id(turn.get(\"thread_id\")?)?", "id(turn.get(\"thread_id\").or_else(|| turn.get(\"session_id\"))?)?"],
  a_string_is_a_turn: ["signs", "(None, Some(turn)) if turn.get(\"thread_source\")?", "(None, Some(turn)) if turn.is_string() => Sign::Codex { thread_id: id(turn)? }, (None, Some(turn)) if turn.get(\"thread_source\")?"],
  without_a_word: ["writer", "            found\n", "            found.or_else(|| log.session(tab).ok()?.conversation().map(|c| c.id.clone()))\n"],
  main_overrules_subagent: ["writer", "word.grant = None;", "word.grant = grant.clone();"],
  first_word_wins: ["writer", "if word.grant != grant {", "if false {"],
  a_script_can_vouch: ["writer", "caller::started_by(caller, roots) else {\n        return Ok(());", "caller::started_by(caller, roots).or_else(|e| match note { Note::Claude { .. } => caller::session_of(caller, roots), _ => Err(e) }) else { return Ok(());"],
  no_hook_conversation: ["signs", "id(input.get(\"session_id\")?)?", "id(input.get(\"session_id\")?).unwrap_or_default()"],
  a_second_call: ["writer", "word.grant.take()", "word.grant.clone()"],
  another_tool_use: ["writer", "words.get_mut(&tool_use_id)", "words.values_mut().next()"],
  another_tool: ["writer", "&& tool == write.tool", "&& true"],
  another_tab: ["writer", "let mut found = None;", "let mut found = None; let tab = log.sessions().find(|s| s.words.0.contains_key(&tool_use_id)).map(|s| s.id().to_owned()).unwrap_or_else(|| tab.to_owned()); let tab = tab.as_str();"],
  no_deadline: ["writer", "now < word.until", "now <= word.until"],
  words_survive_restart: ["mod", "#[serde(skip)]\n    pub(crate) words:", "#[serde(default)]\n    pub(crate) words:"],
  new_root_keeps_word: ["writer", "word.root == root && now", "now"],
  ended_can_write: ["writer", "!session.ended()\n        && session.is_managed()", "session.is_managed()"],
  unmanaged_can_write: ["writer", "&& session.is_managed()", ""],
  background_can_write: ["writer", "&& !session.goes_on_elsewhere()", ""],
  copy_can_write: ["writer", "&& session.copy().is_none()", ""],
  unknown_first_can_write: ["writer", "log.first_session(tab)? else", "log.first_session(tab)?.or(Some(tab.into())) else"],
  a_script_can_call: ["writer", "caller::started_by(caller, roots) else {\n        return Ok(Err(Refused::NoTab));", "caller::session_of(caller, roots) else { return Ok(Err(Refused::NoTab));"],
  wrong_harness_can_write: ["writer", "        _ => None,\n    };", "        _ => Some(tab.to_owned()),\n    };"],
  a_script_can_start: ["writer", "caller::started_by(caller, roots) else {\n        return Ok(());", "caller::started_by(caller, roots).or_else(|e| match note { Note::Codex { .. } => caller::session_of(caller, roots), _ => Err(e) }) else { return Ok(());"],
  a_subagent_can_start: ["signs", "Harness::Codex if !subagent =>", "Harness::Codex =>"],
  start_alone_counts: ["writer", "s.threads.observe(thread, event);", "if event != ThreadEvent::Prompt { s.threads.observe(thread, event); }"],
  session_instead_of_thread: ["signs", "id(turn.get(\"thread_id\")?)?", "id(turn.get(\"session_id\")?)?"],
  non_user_thread: ["signs", "turn.get(\"thread_source\")?.as_str()? == \"user\"", "turn.get(\"thread_source\")?.is_string()"],
  forgets_a_fork: ["writer", "self.origins.insert(thread.clone(), Origin::Fork);", "self.origins.insert(thread.clone(), Origin::Startup);"],
  all_resumes_are_good: ["writer", "ThreadEvent::Resume | ThreadEvent::Prompt => {}", "ThreadEvent::Resume => {self.origins.insert(thread.clone(), Origin::Startup);}, ThreadEvent::Prompt => {}"],
  shares_origins: ["writer", "session.threads.allows(&thread_id)", "log.sessions().any(|s| s.threads.allows(&thread_id))"],
  manual_resume_inherits: ["writer", "by == OpenedBy::Person || ", ""],
  inherits_other_origins: ["log", "if let Some(origin) = plan.inherited {", "if let Some(old) = session.place().and_then(|p| p.resumed_from.as_ref()).and_then(|id| self.sessions.get(id)) { session.threads = old.threads.clone(); } else if let Some(origin) = plan.inherited {"],
  loses_known_origin: ["mod", "#[serde(\n        default,\n        skip_serializing_if = \"crate::handoff::writer::Threads::empty\"\n    )]", "#[serde(skip)]"],
  takes_an_unknown_thread: ["writer", "self.origins.get(thread) == Some(&Origin::Startup)", "self.origins.get(thread) != Some(&Origin::Fork)"],
  // The first session of a line, from specs/handoff-line.spock. The three paths
  // meet in forget: erased, timed out after the last ack, refused with events left.
  no_note_on_erase: ["line", "if let Some(first) = first {", "if let Some(first) = first.filter(|_| !self.sessions[id].erasable()) {"],
  no_note_after_timeout: ["line", "if let Some(first) = first {", "if let Some(first) = first.filter(|_| self.sessions[id].erasable() || !self.sessions[id].is_over()) {"],
  no_note_on_refusal: ["line", "if let Some(first) = first {", "if let Some(first) = first.filter(|_| self.sessions[id].erasable() || self.sessions[id].is_over()) {"],
  waits_for_the_successor: ["line", "if let Some(first) = first {", "if let Some(first) = first.filter(|_| self.sessions().any(|s| s.place().and_then(|p| p.resumed_from.as_deref()) == Some(id))) {"],
  only_the_parent_is_kept: ["line", "session: id.to_owned(),\n                first,", "session: id.to_owned(), first: id.to_owned(),"],
  guesses_at_a_gap: ["line", "io::ErrorKind::NotFound => return Ok(None)", "io::ErrorKind::NotFound => return Ok(Some(before.to_owned()))"],
  removes_before_saving: ["line", "self.save_first(id, &file, first)?;\n        fs::remove_file(&file)?;", "fs::remove_file(&file)?; self.save_first(id, &file, first)?;"],
  drops_a_sessions_note: ["line", ".chain(opening)", ".take(0).chain(opening)"],
  drops_a_pending_opens_note: ["line", ".chain(opening)", ".chain(opening.take(0))"],
  keeps_unused_notes: ["line", "&& !needed.contains(&path)", "&& false"],
  a_cycle_has_a_first: ["line", "if !seen.insert(session.id()) {\n                return Ok(None);", "if !seen.insert(session.id()) { return Ok(Some(session.id().to_owned()));"],
  // The reading tools for handoffs, from specs/handoff-reads.spock.
  anything_in_the_tab_reads_records: ["handoff", "caller::started_by(caller, roots)", "caller::session_of(caller, roots)"],
  an_ended_session_reads_records: ["handoff", ".filter(|s| !s.ended())", ""],
  the_whole_store_is_listed: ["handoff", "pending::rebuild_of(project, store,", "pending::rebuild(store,"],
  a_moved_session_is_told_the_rest: ["handoff", "Err(Unanswered::Moved) => return Err(Refused::Moved),", 'Err(Unanswered::Moved) => return Ok(Err("it has moved".into())),'],
  the_latest_revision_names_the_offer: ["handoffStore", "self.at(start.against)", "self.at(self.latest.tip.revision)"],
  several_offers_are_one: ["offer", "if offers.next().is_some() {", "if false {"],
  two_digests_name_an_offer: ["offer", "if named != Some(offer.sha256.as_str()) {", "if false {"],
  records_are_read_after_ono: ["handoff", `    let now = ono.now();
    let whole = match store.read_through(&task, &wakes, now) {`, `    let early = store.read(&task, &wakes, Timestamp(0)).map(|latest| {
        let said = AboutTask::ask(&latest, adapter, ono);
        ask(&latest, &said, ono)
    });
    let mut ask = |_: &Latest, _: &AboutTask, _: &mut _| early.unwrap_or(Err(Refused::Moved));
    let whole = match store.read_through(&task, &wakes, Timestamp(0)) {`],
  nobody_asked_and_the_texts_match: ["handoffProject", "Err(why) => (unseen(ContentFact::Unknown, read_at), Some(why)),", "Err(why) => (Observed { fact: ContentFact::Matches, asked_at: Timestamp(u64::MAX), answered_at: Timestamp(u64::MAX) }, Some(why)),"],
  nobody_asked_and_nothing_was_begun: ["handoffProject", "vec![unseen(ActionFact::Unknown(Why::NotAnswered), read_at)]", "vec![Observed { fact: ActionFact::NotStarted, asked_at: Timestamp(u64::MAX), answered_at: Timestamp(u64::MAX) }]"],
  unknown_tasks_are_dropped: ["handoffProject", "self.unanswered.borrow_mut().insert(scope, why);\n            unseen(WorkFact::Unknown, self.began)", "Observed { fact: WorkFact::Over, asked_at: Timestamp(u64::MAX), answered_at: Timestamp(u64::MAX) }"],
  held_tasks_are_dropped: ["handoffView", "let tasks = found.tasks.into_iter().map(", "let tasks = found.tasks.into_iter().filter(|of| !matches!(of.state, pending::State::Held(_))).map("],
  status_ignores_the_wake: ["handoff", "store.read_through(&task, &wakes, now)", "store.read_through(&task, &[], now)"],
  pending_ignores_the_wake: ["handoff", "pending::rebuild_of(project, store, &wakes,", "pending::rebuild_of(project, store, &[],"],
  // Then nothing is open in it.
  a_store_that_nobody_named_is_made: ["handoff", "let store = store.ok_or_else(|| Untold::NoStore(project.clone()))?;", 'let made = state.join("made.git"); let store = store.unwrap_or(&made); let _ = std::process::Command::new("git").args(["init", "-q", "--bare"]).arg(&made).status();'],
  a_store_that_is_gone_is_made_anew: ["handoff", "GitStore::open(store).map_err(", 'if !store.exists() { let _ = std::process::Command::new("git").args(["init", "-q", "--bare"]).arg(store).status(); }\n    GitStore::open(store).map_err('],
  a_taken_prompt_reads_as_cleared: ["handoffFacts", "if !has_answered || !is_clear(", "if !is_clear("],
  a_waiting_prompt_reads_as_taken: ["handoffView", "PromptFact::Queued => (PromptState::Queued,", "PromptFact::Queued => (PromptState::Taken,"],
  an_unasked_prompt_waits: ["handoffView", "PromptFact::Unknown(why) => (PromptState::Unknown,", "PromptFact::Unknown(why) => (PromptState::Queued,"],
  // Which program onod runs for a project, from specs/handoff-adapter.spock.
  runs_the_file_at_the_path: ["adapter", "Program::start(&copy)", "Program::start(Path::new(&approved.path))"],
  looks_only_when_it_is_set: ["adapter", "self.adapters.whole(self.project, &approved.sha256)?", "self.adapters.copy(self.project, &approved.sha256)"],
  sets_it_where_no_password_is_asked: ["handoffCommand", "if !machine.asks_for_a_password()? {", "if !machine.asks_for_a_password()? && false {"],
  runs_what_another_project_has_approved: ["adapter", "Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),", `Err(error) if error.kind() == ErrorKind::NotFound => {
                let file = self.file(project);
                let all = file.parent().and_then(|directory| std::fs::read_dir(directory).ok()).into_iter().flatten().flatten();
                Ok(all.filter_map(|entry| std::fs::read(entry.path()).ok())
                    .filter_map(|text| serde_json::from_slice::<Approval>(&text).ok())
                    .find_map(|approval| approval.adapter))
            }`],
  approves_the_file_as_it_is_by_then: ["handoffCommand", "    let adapters = machine.adapters();\n    let file =", `    let (mut approval, mut program) = (approval.clone(), program.to_vec());
    if let Some(adapter) = &mut approval.adapter {
        program = adapter::read(Path::new(&adapter.path)).map_err(|e| e.to_string())?;
        adapter.sha256 = Digest::of(&program);
    }
    let (approval, program) = (&approval, &program[..]);
    let adapters = machine.adapters();
    let file =`],
  removes_it_before_a_person_agrees: ["handoffCommand", '    let done = "Removed.', '    let _ = std::fs::remove_file(machine.adapters().file(project));\n    let done = "Removed.'],
  // Without the copy too, there would be nothing left to see of it.
  removes_only_the_copy: ["handoffCommand", `        adapter: None,
    };
    let done = "Removed. Whatever only the project knows is unknown from now on.";
    approve(machine, &approval, &[], done, no_sudo, out)`, `        adapter: machine.adapters().approved(project).ok().flatten(),
    };
    let done = "Removed. Whatever only the project knows is unknown from now on.";
    let copy = approval.adapter.as_ref().map(|adapter| machine.adapters().copy(project, &adapter.sha256));
    let program = copy.and_then(|copy| std::fs::read(copy).ok()).unwrap_or_default();
    approve(machine, &approval, &program, done, no_sudo, out)`],
  one_file_for_all_projects: ["adapter", "let name = project.as_file_name();\n        match &self.place", 'let name = "all";\n        match &self.place'],
  one_folder_for_projects_that_differ_in_capitals: ["adapter", 'self.file(project).with_extension("")', 'self.file(project).with_file_name(format!("adapter.{}", project.as_str()))'],
  takes_the_path_of_the_person: ["program", '.env("PATH", PATH)', '.env("PATH", env::var_os("PATH").unwrap_or_default())'],
  names_the_copy_that_is_approved_by_then: ["adapter", "            self.aside = program.end();\n", "            self.aside = program.end();\n            self.by = self.adapters.approved(self.project).ok().flatten();\n"],
  copies_under_one_name: ["adapter", "self.folder(project).join(sha256.as_str())", '{ let _ = sha256; self.folder(project).join("adapter") }'],
  leaves_a_copy_that_is_there: ["asRoot", '/bin/mv -f "$new" "$1" && shift 3', '{ [ -e "$1" ] || /bin/mv -f "$new" "$1"; } && shift 3'],
  // The file is exchanged after a person has seen its digest.
  keeps_whatever_it_is_given: ["asRoot", 'if [ "${sum%% *}" != "$2" ]; then', "if false; then"],
  // The copy is exchanged after onod has looked at it. This is where the copies were at first.
  keeps_the_copies_where_the_user_can_write: ["adapter", 'self.file(project).with_extension("")', `{
            let file = self.file(project);
            let root = file.ancestors().nth(2).unwrap_or(&file);
            root.join("state/adapters").join(project.as_file_name())
        }`],
  // How many of them run at a time.
  runs_a_project_twice_at_once: ["adapter", "while !is_next(&lines) {", "while false && !is_next(&lines) {"],
  swaps_the_two_waiters: ["adapter", ".push_back(number);", `.push_back(number);
        let line = lines.of.get_mut(project).unwrap();
        if line.len() == 3 { line.swap(1, 2); }`],
  leaves_the_program_when_it_is_answered: ["program", `        if let Ok(group) = libc::pid_t::try_from(self.child.id()) {
            // SAFETY: kill has no preconditions, and the group is that of a child that nobody has waited for.
            unsafe { libc::kill(-group, libc::SIGKILL) };
        }
        // It can have gone to another group.
        let _ = self.child.kill();
        let _ = self.child.wait();
`, "        std::mem::forget(std::os::fd::AsFd::as_fd(&pipes.questions).try_clone_to_owned());\n"],
  whoever_has_ended_keeps_its_place: ["adapter", "line.retain(|number| *number != self.number);", ""],
  the_limit_counts_from_the_start_of_the_program: ["adapter", "        self.by = Some(approved);\n", "        self.by = Some(approved);\n        self.until = Instant::now() + self.adapters.limits.call;\n"],
  waits_for_the_output_to_close: ["program", "        let mut most = REST;\n", `        while !matches!(pipes.answers.read(&mut [0; 1024]), Ok(0)) {
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut most = REST;
`],
  waits_for_the_error_output_to_close: ["program", "        let mut most = REST;\n", `        while pipes.errors.is_some() {
            pipes.read_errors(&mut self.aside);
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        let mut most = REST;
`],
  a_busy_project_holds_up_the_line: ["adapter", "line.and_then(VecDeque::front) == Some(&number)", "line.is_some() && lines.of.values().flatten().min() == Some(&number)"],
  two_places_for_the_machine: ["adapter", "line.and_then(VecDeque::front) == Some(&number)", "line.and_then(VecDeque::front) == Some(&number) && lines.of.values().filter_map(VecDeque::front).filter(|other| **other < number).count() < 2"],
  goes_on_for_nobody: ["program", "if !is_waited_for() {", "if !is_waited_for() && false {"],
  stays_in_the_line_for_nobody: ["adapter", "} else if !is_waited_for() {", "} else if !is_waited_for() && false {"],
  // What the program is asked, and which of its answers count, from specs/handoff-answers.spock.
  an_early_end_is_no_evidence: ["handoffProject", "Err(why) => (not_answered(), Some(why)),", "Err(Failure::Ended) => { let now = ono.now(); (vec![Observed { fact: ActionFact::Unknown(Why::NoEvidence), asked_at: now, answered_at: now }], None) }\n            Err(why) => (not_answered(), Some(why)),"],
  a_time_limit_is_missing: ["handoffProject", "Err(why) => (unseen(ContentFact::Unknown, read_at), Some(why)),", "Err(Failure::TooSlow) => { let now = ono.now(); (Observed { fact: ContentFact::Missing, asked_at: now, answered_at: now }, None) }\n            Err(why) => (unseen(ContentFact::Unknown, read_at), Some(why)),"],
  a_task_is_over_if_nobody_answers: ["handoffProject", "self.unanswered.borrow_mut().insert(scope, why);\n            unseen(WorkFact::Unknown, self.began)", "let now = ono.now(); let _ = (scope, why);\n            Observed { fact: WorkFact::Over, asked_at: now, answered_at: now }"],
  not_answered_becomes_unread: ["handoffProject", "vec![unseen(ActionFact::Unknown(Why::NotAnswered), read_at)]", "vec![unseen(ActionFact::Unknown(Why::Unread), read_at)]"],
  an_answer_with_another_id_counts: ["handoffAnswers", "return Err(NoAnswer::AnotherId);", ""],
  ids_can_be_guessed: ["adapter", "let id = new_id().map_err(|error| Failure::NotRun(error.to_string()))?;", 'let id = String::from("guess");'],
  a_failure_does_not_end_the_run: ["adapter", "        if let Err(why) = &answer {", "        if let Err(why) = &answer && false {"],
  unknown_is_an_empty_list: ["handoffProject", "Found::Unknown => None,", "Found::Unknown => Some(vec![at(ActionFact::Unknown(Why::NoEvidence))]),"],
  an_empty_list_has_no_time: ["handoffProject", "Some(vec![at(ActionFact::Unknown(Why::NoEvidence))])", "Some(vec![])"],
  an_unknown_ends_the_run: ["handoffProject", "Ok(seen) => (evidence(seen).unwrap_or_else(not_answered), None),", "Ok(seen) => {\n                if seen.fact == Found::Unknown {\n                    adapter.end();\n                }\n                (evidence(seen).unwrap_or_else(not_answered), None)\n            }"],
  asks_in_the_millisecond_of_the_record: ["handoffProject", "    wait_until_after(after, ono);\n", ""],
  notes_the_time_after_it_has_asked: ["handoffProject", "    let asked_at = ono.now();\n    let fact = adapter.ask(question)?;\n", "    let fact = adapter.ask(question)?;\n    let asked_at = ono.now();\n"],
  notes_the_time_before_the_answer: ["handoffProject", "    let fact = adapter.ask(question)?;\n    let answered_at = ono.now();\n", "    let answered_at = ono.now();\n    let fact = adapter.ask(question)?;\n"],
  // Which hooks belong to a nested agent, from specs/nested-hooks.spock.
  an_update_hides_the_outer_agent: ["caller", "if stamp.is_some_and(", "if false && stamp.is_some_and("],
  only_the_inner_name_changes: ["caller", "nesting_name(outer) == agent", "outer == agent"],
  only_the_outer_name_changes: ["caller", "let agent = nesting_name(first);", "let agent = first;"],
  two_old_copies_differ: ["caller", "nesting_name(outer) == agent", "nesting_name(outer) == agent && !(agent == \"agy\" && first != \"agy\" && outer != \"agy\")"],
  digits_must_fit_a_number: ["caller", "s.bytes().all(|b| b.is_ascii_digit())", "s.parse::<u64>().is_ok()"],
  the_stamp_can_be_empty: ["caller", "!s.is_empty() && s.bytes().all(|b| b.is_ascii_digit())", "s.bytes().all(|b| b.is_ascii_digit())"],
  the_stamp_can_be_text: ["caller", "s.bytes().all(|b| b.is_ascii_digit())", "true"],
  other_numerals_count: ["caller", "s.bytes().all(|b| b.is_ascii_digit())", "s.chars().all(char::is_numeric)"],
  a_prefix_is_enough: ["caller", ".strip_prefix(\"agy.\")", ".strip_prefix(\"agy\").and_then(|s| s.split_once('.').map(|(_, rest)| rest))"],
  the_ending_is_optional: ["caller", "s.strip_suffix(\".old\")", "s.split_once(\".old\").map(|(digits, _)| digits)"],
  all_programs_update_like_agy: ["caller", "fn nesting_name(file: &str) -> &str {", "fn nesting_name(file: &str) -> &str {\n    if let Some((base, suffix)) = file.split_once('.') && let Some(s) = suffix.strip_suffix(\".old\") && !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()) { return base; }"],
  node_is_pi: ["caller", "fn nesting_name(file: &str) -> &str {", "fn nesting_name(file: &str) -> &str {\n    if file == \"node\" { return \"pi\"; }"],
  a_lookalike_is_the_shared_codex: ["caller", "Some(\"codex\") => Refusal::OtherCodex", "Some(s) if s.starts_with(\"codex\") => Refusal::OtherCodex"],
  only_named_harnesses_can_nest: ["caller", "nesting_name(outer) == agent", "nesting_name(outer) == agent && matches!(agent, \"agy\" | \"claude\" | \"codex\" | \"pi\")"],
  // What an agent reports of its turn, from RFD 0013. The last eight, and `a_blocked_turn_takes_no_report`, are not in its list of mutants: rules that it only states.
  any_process_in_the_tab_reports: ["saying", "caller::started_by(caller, roots)", "caller::session_of(caller, roots)"],
  a_report_goes_by_the_pid_alone: ["caller", "|(_, root)| **root == a.process", "|(_, root)| root.pid == a.process.pid"],
  one_process_may_be_in_between: ["caller", "chain.get(1).and_then(tab_of)", "chain.iter().skip(1).take(2).find_map(tab_of)"],
  a_marked_subagent_reports: ["saying", "if marks.contains(&Mark::ParentConversation) {", "if false {"],
  agys_main_agent_is_turned_away: ["saying", "if marks.contains(&Mark::ParentConversation) {", "if !marks.is_empty() {"],
  codex_reports: ["saying", "Harness::Claude | Harness::Agy => {}\n        other @ (Harness::Codex | Harness::Pi)", "Harness::Claude | Harness::Agy | Harness::Codex => {}\n        other @ Harness::Pi"],
  a_report_needs_no_new_read: ["reported", "match self.checked_read(id, tab, clock, deadline)? {", "match main(&self.session(id)?.records).cloned().ok_or(Unread::NoStatus) {"],
  a_report_needs_no_rex: ["reported", "Err(why) => return Ok(Err(Refused::Unread(why))),", "Err(why) => match main(&self.session(id)?.records) { Some(known) => known.status.clone(), None => return Ok(Err(Refused::Unread(why))) },"],
  a_report_takes_the_last_turn: ["reported", "return Ok(Err(Refused::NoTurn));", `
            let last = s.events.iter().rev().find_map(|e| match &e.event { Lifecycle::TurnEnded { turn, .. } => Some(turn.clone()), _ => None });
            let Some(turn) = last else { return Ok(Err(Refused::NoTurn)) };
            let summary = summary.as_str().to_owned();
            self.update(id, |s| s.emit(Lifecycle::Reported { turn, state, summary }))?;
            return Ok(Ok(()));`],
  a_blocked_turn_takes_no_report: ["reported", "matches!(status, Status::Working | Status::Blocked { .. })", "matches!(status, Status::Working)"],
  a_report_at_rest_counts: ["reported", "matches!(status, Status::Working | Status::Blocked { .. })", "true"],
  a_report_ignores_doubt: ["reported", "if s.may_work_for_another() {", "if false {"],
  any_doubt_refuses_a_report: ["reported", "if s.may_work_for_another() {", "if s.went_on || s.doubt.is_some() {"],
  a_conversation_elsewhere_reports: ["saying", "if session.goes_on_elsewhere() || session.copy().is_some() {", "if false {"],
  nobody_looks_whether_the_caller_waits: ["reported", "if !waits() {", "if false {"],
  the_caller_is_looked_for_before_the_read: ["reported", "let deadline = clock.awake_ms().saturating_add(READ_MS);", "let waited = waits(); let waits = || waited; let deadline = clock.awake_ms().saturating_add(READ_MS);"],
  done_leaves_the_rest_owed: ["reported", "open.owes_rest = state != ReportState::Done;", "open.owes_rest |= state != ReportState::Done;"],
  a_rest_is_owed_for_good: ["input", "t.owes_rest = false;", ""],
  work_ends_only_a_rest_that_is_news: ["input", "&& let Some(turn) = &session.turn\n        {\n            let due = match moment {", "&& let Some(turn) = &session.turn\n            && turn.tells_rest()\n        {\n            let due = match moment {"],
  agy_goes_on_resting_when_it_reports: ["reported", "if self.session(id)?.harness == Harness::Agy {", "if false {"],
  a_subagents_report_ends_the_rest: ["reported", "if self.session(id)?.harness == Harness::Agy {", "if true {"],
  trouble_makes_no_rest_news: ["mod", "!self.rest_told || self.owes_rest", "!self.rest_told"],
  reports_have_no_limit: ["reported", "if open.reports >= MOST {", "if false {"],
  a_restart_forgets_the_count: ["mod", "#[serde(default)]\n    reports: u8", "#[serde(skip)]\n    reports: u8"],
  a_restart_forgets_the_owed_rest: ["mod", "#[serde(default)]\n    owes_rest: bool", "#[serde(skip)]\n    owes_rest: bool"],
  an_unadopted_agent_reports: ["saying", "if !session.is_managed() {", "if false {"],
  an_old_worker_is_not_noticed: ["reporting", "if self.has_connection() && !self.questions.takes_reports {", "if false {"],
  an_old_worker_hears_the_report: ["outgoing", 'Lifecycle::Reported { .. } if !self.tells_reports => Some("onod/reported"),', ""],
  // As for a stop. But only a prompt that `agy` has sent makes its agent call.
  a_starting_agy_cannot_report: ["reported", "if s.may_work_for_another() {", "if s.may_work_for_another() || s.start.is_some() {"],
  // Who gets the tool for that, and who is told of it.
  a_session_without_the_tool_is_told_of_it: ["engine", ".context(&parsed.hook, assignment, session.report_tool())", ".context(&parsed.hook, assignment, report::tool(harness))"],
  a_session_without_the_tool_is_told_in_a_prompt: ["input", "assignment_text(a, s.report_tool())", "assignment_text(a, ono_harnesses::report::tool(s.harness))"],
  an_orchestrator_is_told_to_report: ["context", "let (Role::Worker, Some(tool)) = (role, tool) else {", "let (_, Some(tool)) = (role, tool) else {"],
  the_permission_for_reports_is_left_out: ["claude", ".option(settings.0, Some(&settings.1))", ""],
  a_resumed_claude_gets_no_tool: ["claude", 'Ok(self\n            .command(&request)?\n            .option("--resume"', 'let request = LaunchRequest { reporter: None, ..request };\n        Ok(self\n            .command(&request)?\n            .option("--resume"'],
  agy_needs_no_server_for_reports: ["tool", "Harness::Agy => agy_is_ready(config_dir, ono),", "Harness::Agy => match agy_is_ready(config_dir, ono) { Err(Lacks::Server(_)) => Ok(()), other => other },"],
  agy_needs_no_rule_for_reports: ["tool", "if !is_allowed || has(", "if has("],
  agy_may_ask_about_reports: ["tool", 'Some("strict")', 'Some("never")'],
  a_restart_forgets_the_report_tool: ["mod", "#[serde(default)]\n    pub report_tool: bool", "#[serde(skip)]\n    pub report_tool: bool"],
  an_old_session_counts_as_having_the_tool: ["mod", "#[serde(default)]\n    pub report_tool: bool,\n}", '#[serde(default = "had_it")]\n    pub report_tool: bool,\n}\nfn had_it() -> bool {\n    true\n}'],
  a_hook_does_not_name_the_tool: ["engine", ".context(&parsed.hook, assignment, session.report_tool())", ".context(&parsed.hook, assignment, None)"],
  a_prompt_does_not_name_the_tool: ["input", "assignment_text(a, s.report_tool())", "assignment_text(a, None)"],
  agy_is_given_the_name_of_claudes_tool: ["tool", "Harness::Agy => Some(AGY_TOOL),", "Harness::Agy => Some(CLAUDE_TOOL),"],
  no_hook_looks_at_reports: ["tool", '"matcher": CLAUDE_TOOL, "hooks": [check]', '"matcher": "Bash", "hooks": [check]'],
  a_subagent_of_claude_may_report: ["tool", "Ok(call.agent_id.map(|_| refusal.to_string()))", "Ok(call.agent_id.and_then(|_| None))"],
  a_failed_check_lets_the_report_through: ["tool", '"timeout": CHECK_SECONDS,\n        "onFailure": "block"', '"timeout": CHECK_SECONDS,\n        "onFailure": "continue"'],
  an_agent_type_counts_as_a_subagent: ["tool", "    agent_id: Option<String>,\n", '    #[serde(rename = "agent_type")]\n    agent_id: Option<String>,\n'],
  // The effect of a late or lost Rex answer.
  close_breaks_the_link: ["engine", 'self.note(&format!("no answer closing {session}: {e}"));', "self.disconnect(&e)?;"],
  no_answer_means_failure: ["engine", "Err(CloseError::Unanswered(e)) => {", "Err(CloseError::Unanswered(e)) => { return Ok(Some(report(&request, &session, HostResult::Failed { reason: e.to_string() })));"],
  cannot_replace_the_closer: ["link", "*current = Some(driver);", "*current = Some(driver); } else { self.closed.store(true, Ordering::Relaxed);"],
  a_refusal_breaks_the_closer: ["link", "if !matches!(result, Err(CloseError::Unanswered(_))) {", "if result.is_ok() {"],
  every_tab_waits_for_one_key: ["link", "KEY_WAIT.saturating_sub(start.elapsed())", "KEY_WAIT"],
  five_seconds_for_a_save: ["control", "REPLY_TIMEOUT: Duration = Duration::from_secs(15)", "REPLY_TIMEOUT: Duration = Duration::from_secs(5)"],
  hidden_report_blocks_typing: ["status", "s.reopen(records, clock)", "s.reopen(s.records.clone(), clock)"],
  typing_without_reading: ["input","if let Err(why) = self.checked_read(id, tab, clock, deadline)? {\n            return Ok(Check::Failed(why));","if let Some(why) = None::<Unread> {\n            return Ok(Check::Failed(why));"],
  a_later_stop_wipes_held_text: ["input", "if s.hold.is_none() {", "if true {"],
  undo_before_the_event_is_handled: ["status", "Change::Hidden | Change::Returned => self.hide(Abandoned::OutOfSight)", "Change::Hidden | Change::Returned => Ok(())"],
  unchanged_tab_is_not_ready_again: ["status", "s.reopen(records, clock)", "if s.records==records{s.closing=false;s.read_since_connect=true;Ok(())}else{s.reopen(records, clock)}"],
  wait_goes_on_after_a_gap: ["status", "self.absence = None;\n        self.closed = None;\n        self.missing = None;\n        self.searched", "self.closed = None;\n        self.missing = None;\n        self.searched"],
  wiping_after_a_later_turn_began: ["input", "let wiped = s.wipe == Some(at)\n                && read\n                    == Ok(Report {\n                        status: Status::Idle,\n                        updated_at: at,\n                    })", "let wiped = read.is_ok()"],
  any_turn_lifts_the_hold: ["input", "if self.session(id)?.ended\n            || matches!", "if matches!(moment,Moment::AgentPrompt){self.update(id,|s|{s.hold=None;s.refresh()})?;} if self.session(id)?.ended || matches!"],
  wiping_on_old_reports: ["input", "if s.records == records", "if true"],
  hold_waits_for_the_paste: ["input","            && s.hold.is_none()\n            && !s.closing\n            && !s.ended\n            && matches!(s.slot, Slot::Typing { .. });","            && !s.closing\n            && !s.ended;"],
  clear_hook_excuses_the_next_turn: ["input", "if self.session(id)?.ended\n            || matches!", "if matches!(moment,Moment::Clear){self.update(id,|s|{s.hold=None;s.refresh()})?;} if self.session(id)?.ended || matches!"],
  old_clear_after_an_unseen_turn: ["status", "self.hold = Some(id.clone());", "self.hold.get_or_insert(id.clone());"],
  pasting_on_old_reports: ["input", "if s.records == records", "if true"],
  restart_forgets_the_text: ["status", "if held {", "if held && !gap {"],
  reconnect_tells_nothing: ["log", "self.managed().flat_map(Session::holds).collect()", "Vec::new()"],
  lifting_is_not_told: ["mod", "out.push(HostReport::TabHold {\n                change: ClearState::Freed { key },\n            });", "();"],
  hold_is_told_only_to_mail: ["mod", "out.push(HostReport::TabHold {\n                change: ClearState::Active(h),\n            });", "();"],
  link_from_a_late_read: ["input", "                    s.confirmation(report, false,", "                    s.confirmation(report, true,"],
  link_survives_a_gap: ["status", "self.expecting = None;\n        self.abandon(why);", "self.abandon(why);"],
  link_survives_another_prompt: ["input", "s.expecting = None;", "();"],
  new_idle_proves_the_turn: ["status", "| Status::Blocked { .. }\n                        | Status::Done", "| Status::Idle | Status::Blocked { .. }\n                        | Status::Done"],
  tab_is_free_once_taken: ["input", "report.status == Status::Working {\n                if link", "true {\n                if link"],
  old_report_confirms_the_turn: ["input","if confirmed || is_persons","if confirmed { let old=main(&self.session(id)?.records).cloned(); if let Some(r)=old{self.update(id,|s|s.confirmation(r,true,clock.awake_ms()))?;} return Ok(true); } if is_persons"],
  settling_frees_the_tab: ["held","self.slot = Slot::Dirty(key.clone());","self.slot = Slot::Free;"],
  any_clear_frees_the_tab: ["held","Some(&key.attempt) == attempt","true"],
  any_hook_confirms: ["input","let mut found = self.texts_in(prompt);","let mut found: Vec<_> = self.receipts.iter().map(|r| r.key.clone()).collect();"],
  restart_types_again: ["status","self.abandon(why);\n        self.lose_sight();","self.slot = Slot::Free;self.receipts.clear();"],
  taken_prompt_is_forgotten: ["input","r.key.message == k.message && r.result.is_taken()","false && r.result.is_taken()"],
  third_enter: ["input", "enters >= 2", "enters >= 3"],
  unmarked_prompt_is_ignored: ["input","if earlier || is_persons {","if earlier {"],
  late_stop_hits_the_next_turn: ["input", "s.turn() != Some(turn)", "false"],
  stop_trusts_old_reports: ["input", "if s.records == records", "if true"],
  escape_during_a_question: ["input", "blocked(&s.records) || s.approval", "false"],
  key_before_writing_it_down: ["input", "s.stops.insert(turn.clone(), StopResult::Uncertain);", "() ;"],
  lost_reply_counts_as_not_sent: ["input", "return Ok(StopResult::Uncertain)", "return Ok(StopResult::Unavailable)"],
  id_survives_a_gap: ["table", "if now == before\n        || now\n", "if now == before || !matches!(state.turn, Turn::Closed) && matches!(now.map(|r| &r.status), Some(Status::Working | Status::Blocked { .. }))\n        || now\n"],
  question_after_a_gap_hides_the_id: ["table", "state.turn = Turn::PossiblyOpen {\n                id: id.clone(),\n                published: true,\n            };\n            Some(Lifecycle::Working)", "None"],
  interrupted_tab_stays_free: ["status", "if held {", "if false {"],
  every_interruption_is_wiped: ["status", "self.sent.as_ref() == Some(turn)", "true"],
  any_clear_lifts_the_hold: ["held","hold == s.hold.as_ref()","true"],
  uncertain_escape_allows_a_wipe: ["input", "if !tab.escape()", "if !tab.escape() && false"],
  wipe_survives_a_gap: ["status", "self.sent = None;\n        self.wipe = None;", "self.sent=self.stops.iter().find(|(_,r)|**r==StopResult::Sent).map(|(id,_)|id.clone());"],
  hidden_counts_as_ended: ["status", "Change::Returned => self.hide(Abandoned::OutOfSight)", "Change::Returned => self.end(EndReason::Normal,false,None)"],
  start_does_not_wait: ["status", "asked_ms.saturating_sub(since_ms) >= UNDO_MS", "true"],
  returned_tab_is_not_read: ["status", "s.reopen(records, clock)", "{s.closing=false;s.read_since_connect=true;Ok(())}"],
  closed_turn_is_not_stranded: ["table", "!matches!(state.turn, Turn::Closed) || !was_read(state.tab)", "!was_read(state.tab)"],
  reconnect_does_not_wait: ["status", "if !self.read_since_connect {\n            if self.boot", "if false {\n            if self.boot"],
  wait_goes_on_after_a_return: ["status", "s.absence = None;", "();"],
  wait_ends_behind_the_stream: ["status", "if processed < seq {", "if processed < seq && self.closed.is_some() {"],
  block_closed_ends_the_session: ["status", "self.closed = Some(Closed::default());\n                self.searched = true;\n                Ok(())", "self.observe(Observation::Live(Change::BlockClosed), clock)"],
  missing_after_block_closed_is_gone: ["status", "quiet.gone_ms >= MOVE_MS", "true"],
  moved_tab_is_looked_for_where_it_was: ["status", "place.tab = tab.0;", "drop((place, tab));"],
  short_wait_goes_on_after_a_move: ["status", "self.closed = None;\n        self.missing = None;\n        self.searched", "self.missing = None;\n        self.searched"],
  short_wait_ends_behind_the_stream: ["status", "if processed < seq {", "if processed < seq && self.closed.is_none() {"],
  unanswered_second_counts: ["status", "(read.is_none() || s.missing.take().is_some())", "s.missing.take().is_some()"],
  late_second_counts: ["status", "(read.is_none() || s.missing.take().is_some())", "read.is_none()"],
  a_long_pause_starts_over: ["status", "match closed.quiet {", "match closed.quiet.filter(|q| asked_ms.saturating_sub(q.asked_ms) < 2 * POLL_MS) {"],
  a_standstill_counts_whole: ["status", ".min(POLL_MS)", ""],
  missing_after_a_gap_is_not_stranded: ["table", "!matches!(state.turn, Turn::Closed) || !was_read(state.tab)", "!matches!(state.turn, Turn::Closed)"],
  a_lost_answer_counts_as_failed: ["opens", "OpenError::Refused(error) =>", "OpenError::Refused(error) | OpenError::Unanswered(error) =>"],
  open_is_not_written_down: ["opens", "self.requests.start(request, session, plan)", "Ok(drop((request, session, plan)))"],
  placeholder_opens_another_way: ["opens", "rex.reopen(&self.key, self.opened_as,", "rex.reopen(&self.key, if self.opened_as == OpenedAs::Tab { OpenedAs::Split } else { OpenedAs::Tab },"],
  missing_counts_as_gone: ["opens", "asked_ms.saturating_sub(absence.since_ms) >= ABSENCE_MS", "true"],
  moved_counts_as_gone: ["opens", "if now.handled < seq {", "if now.news.is_some() { return Verdict::NoTab; } if now.handled < seq {"],
  placeholder_is_followed: ["opens", "program.is_some_and(|name| ![", "program.is_some_and(|name| true || !["],
  starting_program_is_followed: ["opens", '!["rex", "ono",', '!["ono",'],
  any_file_is_trusted: ["opens", "placeholder::has_signed(&file, &answer.block)", "fs::read(&file).is_ok_and(|ids| !ids.is_empty())"],
  old_key_is_trusted: ["opens", "age.is_some_and(|age| age < TRUST_MS)", "age.is_some()"],
  key_is_trusted_after_rex_restarts: ["opens", "&& self.instance == instance", "&& (true || self.instance == instance)"],
  gone_behind_the_stream: ["opens", "if now.handled < seq {", "if false {"],
  return_does_not_restart_the_wait: ["opens", "Some(absence) if absence.news == now.news =>", "Some(absence) =>"],
  gap_does_not_restart_the_wait: ["opens", "for waiting in self.waiting.values_mut() {\n            waiting.absence = None;", "for waiting in self.waiting.values_mut() {"],
  old_reply_ends_the_wait: ["opens", "asked_ms.saturating_sub(absence.since_ms)", "now.awake_ms.saturating_sub(absence.since_ms)"],
  person_settles_too_early: ["opens", "plan.can_be_trusted(now_ms, instance)\n            .then_some(", "false.then_some("],
  one_failed_check_gives_up: ["input","if ms >= PATIENCE_MS {","if true {"],
  clear_only_looks: ["held","tab.delete_text();","();"],
  emptying_is_not_checked: ["held","let done = emptying.empty == 2;","let done = !begins;"],
  text_must_come_first: ["input",".filter(|marker| is_closed(prompt, marker))",".filter(|marker| marker.at == 0 && is_closed(prompt, marker))"],
  late_prompt_changes_nothing: ["input",".is_some_and(|r| r == Receipt::Typed || r.is_given_up())",".is_some_and(|r| r == Receipt::Typed)"],
  resend_ignores_a_late_prompt: ["input","r.key.message == k.message && r.result.is_taken()","r.key == *k && r.result.is_taken()"],
  quoted_marker_confirms: ["input",".filter(|marker| is_closed(prompt, marker))",".filter(|marker| true || is_closed(prompt, marker))"],
  enter_sends_whatever_is_there: ["input","            Check::Changed\n        })","            Check::Unsent\n        })"],
  paste_joins_a_draft: ["input","screen.map(|sc| sc.is_empty_composer(s.harness))","Some(true)"],
  held_tab_needs_a_clear: ["status","self.freeing.turned = true;","();"],
  read_needs_a_clear: ["held","self.freeing.read |= read;","();"],
  tab_heals_without_a_look: ["held","let good = self.rests(id, tab, clock)? && self.composer_is_empty(id, tab, clock);\n        // An event","let good = self.rests(id, tab, clock)?;\n        // An event"],
  turn_outruns_a_resend: ["input","if s.is_outrun(&key, d.seen) {","if false {"],
  gap_hides_a_turn: ["status","self.emit(Lifecycle::Gap)?;","();"],
  restart_forgets_a_read: ["status","self.lose_sight();","self.lose_sight();self.freeing = Freeing::default();"],
  a_refusal_waits_for_an_event: ["input","Slot::Free => self.tend_refusal(id, tab, clock),","Slot::Free => Ok(()),"],
  a_restart_forgets_the_refusal: ["status","self.lose_sight();","self.lose_sight();self.refused = false;"],
  a_refusal_leaves_a_receipt: ["input","s.receipts.retain(|r| r.key != key);","();"],
  own_event_is_a_rename: ["names", "at.revision > self.seen", "true"],
  // This one also stands for an older onod in specs/adoption-and-rename.spock.
  correction_buries_a_rename: ["names", "if was_buried && !self.is_guest()", "if false && was_buried && !self.is_guest()"],
  only_the_last_write_is_kept_in_mind: ["names", "if self.stored.is_theirs {\n                    self.buried.push(", "if self.stored.is_theirs {\n                    self.buried.clear();\n                    self.buried.push("],
  only_the_last_that_waited_is_told: ["names", "self.news.push((self.stored.renames, label));", "self.news = vec![(self.stored.renames, label)];"],
  own_events_are_dug_up: ["names", "at.revision < b.until;\n        let was_buried", "at.revision <= b.until;\n        let was_buried"],
  whose_name_it_is_is_not_on_file: ["names", "    pub is_theirs: bool,", "    #[serde(skip)]\n    pub is_theirs: bool,"],
  a_dug_up_name_counts_as_shown: ["names", "self.stored.agreed = shown;", "let _ = shown;"],
  agents_update_gives_way: ["names", "self.stored.is_theirs &= self.stored.untaken || !is_new;", ""],
  events_do_not_wait_for_the_answer: ["names", "let is_settled = self.stored.stage == Stage::Known && self.stored.writing.is_none();", "let is_settled = self.stored.stage == Stage::Known;"],
  lost_write_is_a_rename: ["names", "self.stored.lost_labels.iter().any(|l| l.label == *label)", "false"],
  lost_write_is_ours_forever: ["names", "&& now.awake_ms < lost.until_ms", ""],
  lost_write_reaches_another_rex: ["names", "lost.era == *now.era &&", ""],
  name_wins_after_a_gap: ["names", "self.look(at.label);\n            return;", "self.stored.agreed = at.label;\n            return;"],
  crossed_name_undoes_a_rename: ["names", "if taken < self.stored.renames {", "if false {"],
  move_is_a_rename: ["names", "if is_same && was_guest == taken {", "if true {"],
  revisions_are_the_same_everywhere: ["names", "self.waits = false;\n        self.seen = at.revision;", "self.waits = false;\n        self.seen = self.seen.max(at.revision);"],
  refused_write_is_repeated: ["names", "Err(_) => self.waits = true,", "Err(_) => {}"],
  older_file_counts_from_zero: ["names", "impl From<Stored> for Names {\n    fn from(stored: Stored) -> Self {", "impl From<Stored> for Names {\n    fn from(mut stored: Stored) -> Self {\n        if stored.stage == Stage::Nothing { stored.stage = Stage::Known; }"],
  named_tab_loses_its_name: ["names", "if is_named_by_tab &&", "if false && is_named_by_tab &&"],
  rename_before_the_first_name_is_missed: ["names", "Stage::Read => {\n                self.stored.stage = Stage::ToldAfterRead;\n                self.sight = Sight::Unread;\n            }", "Stage::Read => self.stored.stage = Stage::Known,"],
  guest_renames_the_window: ["names", "if self.is_lost(&label) || self.is_guest() {", "if self.is_lost(&label) {"],
  untaken_rename_is_written_over: ["names", "&& !self.stored.untaken\n            && !self.waits", "&& !self.waits"],
  repeated_rename_has_the_label_of_now: ["names", "then_some((*renames, wanted))", "then_some((*renames, &self.stored.agreed))"],
  label_of_an_open_is_not_known: ["names", "agreed: sent,", "agreed: None,"],
  write_is_not_stored: ["names", "era: era.clone(),\n        });\n        Some(Write {", "era: era.clone(),\n        });\n        if true { self.stored.writing = None; }\n        Some(Write {"],
  composer_is_not_looked_at: ["rest", "if !screen.is_empty_composer(harness) {", "if false {"],
  dismiss_loops_in_tend_refusal: ["held", "&& attempts < MAX_DISMISS", "&& true"],
  dismiss_ignores_failed_key: ["input", "if !ok {\n                    Some(false)\n                } else if stays {", "if !ok {\n                    Some(true)\n                } else if stays {"],
  unrest_auto_dismisses_banner: ["rest", "if !screen.is_empty_composer(harness) {\n            return Ok(Some(Unrest::Composer));", "if !screen.is_empty_composer(harness) {\n            let _ = tab.dismiss_banner();\n            return Ok(Some(Unrest::Composer));"],
  other_records_are_ignored: ["rest", "s.records.values().any(|r| r.status == Status::Working);", "false;"],
  a_fresh_prompt_is_ignored: ["rest", ".is_some_and(|at| now < at.saturating_add(AFTER_A_PROMPT_MS))", ".is_some_and(|_| false)"],
  typing_goes_on_during_a_restart: ["input", "if s.held_for_restart {", "if false {"],
  lifting_the_hold_is_not_told: ["rest", "if was && !held && s.gate && !s.ended {", "if false {"],
  a_moved_conversation_is_restarted: ["rest", "if self.harness != Harness::Claude {", "if true {"],
  an_agents_own_turn_is_not_a_prompt: ["input", "if by_itself && !self.session(id)?.ended {", "if false {"],
  a_prompt_ends_agys_work: ["rest", "Moment::Stopped { background } if session.harness == Harness::Agy => *background,", "Moment::Stopped { background } if session.harness == Harness::Agy => *background,\n            Moment::Prompt => false,"],
  the_close_does_not_look_again: ["report", "steps.known()", "Ok(None)"],
  the_close_ignores_cancellation: ["report", "if crate::daemon::gone(stream) {", "if false {"],
  a_lost_rex_is_told_as_an_end: ["report", "} => reason.clone(),", "} if reason.is_empty() => reason.clone(),"],
  the_workers_claim_is_kept: ["report", "(_, failed) if !self.opened => failed,", "(_, failed) if false => failed,"],
  refresh_keeps_stale_explanation: ["report", "                outcome.error = said.error;", "                if said.recovery != Recovery::Unverified || outcome.error.is_none() { outcome.error = said.error; }"],
  worker_recovery_is_ignored: ["report", "self.recovery != Recovery::Orchestrator", "self.recovery == Recovery::Unverified"],
  orchestrator_recovery_is_suppressed: ["report", "self.recovery != Recovery::Orchestrator", "true"],
  a_followed_session_is_restarted: ["rest", "(self.goes_on_elsewhere() || self.copy().is_some()).then(|| {", "false.then(|| {"],
  a_dead_successor_is_kept: ["report", "            self.successor = None;\n", ""],
  a_dead_session_holds_the_role: ["report", "self.role = Holder::Unknown;", ""],
  an_unopened_session_is_offered_the_role: ["report", "self.successor.as_deref().filter(|_| self.opened)", "self.successor.as_deref()"],
  a_waiting_question_is_closed: ["rest", "if let Some(busy) = s.busy() {\n            return Ok(Some(Unrest::Busy(busy)));\n        }", ""],
  a_working_agent_is_closed: ["rest", "if let Some(busy) = s.busy() {\n            return Ok(Some(Unrest::Busy(busy)));\n        }\n        // Its turn is over, but a close would end its jobs.\n        if s.rests() {\n            return Ok(Some(Unrest::Background));\n        }\n        // Not only the main record: each of them is something that runs or asks.\n        let works = s.records.values().any(|r| r.status == Status::Working);\n        if works || s.turn.is_some() {", "if false {"],
  gone_hooks_are_not_noticed: ["rest", ".is_ok_and(|text| has_hooks(&text, name)) {", ".is_ok_and(|text| has_hooks(&text, name)) && false {"],
  another_config_directory_is_not_noticed: ["rest", "&& real(opened) != real(&entry.config_dir)", "&& real(opened) != real(&entry.config_dir) && false"],
  a_missing_transcript_is_resumed: ["rest", "match transcript.try_exists() {", "match transcript.try_exists().map(|_| true) {"],
  nothing_is_tied: ["background", "if !self.begun.contains(&agent) =>", "if false && !self.begun.contains(&agent) =>"],
  any_shape_is_tied: ["caller","let above = daemon_of(from_agent)?;","if true { return Some(from_agent.first()?.process); }\n    let above = daemon_of(from_agent)?;"],
  an_agent_below_the_tied_one_counts: ["background","Err(Refusal::Nested) => return Ok(Found::default()),","Err(Refusal::Nested) => known.keys().next().map(String::as_str),"],
  a_new_conversation_is_tied: ["background", "if !self.begun.contains(&agent) =>", "=>"],
  the_conversation_is_tied: ["background", "let Some(prompt) = heard.prompt else {", "let tied = tied.or_else(|| log.sessions().find(|s| s.background().is_some() && s.conversation().is_some_and(|c| c.id == heard.conversation)).map(Session::id));\n        let Some(prompt) = heard.prompt else {"],
  tying_forgets_nothing: ["tie", "if !s.full {", "if false {"],
  a_tie_stays_with_its_first_tab: ["background", "([id], _, Some(agent))", "([id], None, Some(agent))"],
  the_own_prompt_unties_nothing: ["background", "Self::Tab if goes_on(moment) =>", "Self::Tab if false && goes_on(moment) =>"],
  the_move_is_not_noted: ["background", "log.note_move(&id, Moved { from, copy })?;", "drop((from, copy));"],
  the_note_outlives_the_way_back: ["tie","s.elsewhere = false;\n            s.moved = None;","s.elsewhere = false;"],
  the_note_outlives_a_start: ["mod", "s.moved = None;", "();"],
  a_job_of_the_own_process_brings_the_old_one_back: ["background", "Self::Tab if !goes_on(moment) &&", "Self::Tab if false && !goes_on(moment) &&"],
  a_late_marker_of_another_session_counts: ["background", "if !log.is_anothers_prompt(tied, prompt) =>", "=>"],
  an_unsaved_copy_is_resumed: ["background", "is_saved.then(||", "(is_saved || true).then(||"],
  the_window_stays_open: ["tie", "self.entered_at.is_some_and(is_recent)", "(self.entered_at.is_some_and(is_recent) || self.entered_at.is_some())"],
  a_daemon_with_a_terminal_counts: ["caller"," && !daemon.has_terminal?",""],
  a_daemon_below_a_session_counts: ["caller","(!is_below_another).then_some(from_agent.first()?.process)","Some(from_agent.first()?.process)"],
  a_restart_forgets_new_ones: ["background","Ok(bytes) => serde_json::from_slice(&bytes)?,","Ok(_) => Vec::new(),"],
  a_lost_tie_is_forgotten: ["tie","self.elsewhere |= self.background.take().is_some();","self.background = None;"],
  an_open_session_gets_the_note: ["background","let [session] = candidates[..] else {","let open: Vec<_> = candidates.iter().copied().filter(|s| !s.ended()).collect();\n    let candidates = if open.is_empty() { candidates } else { open };\n    let [session] = candidates[..] else {"],
  // crates/ono/drive/settle.mjs
  hello_takes_one_millisecond: ["adoption", "const HELLO_MS: u64 = 2_000;", "const HELLO_MS: u64 = 1;"],
  hello_gets_an_extra_millisecond: ["adoption", "const HELLO_MS: u64 = 2_000;", "const HELLO_MS: u64 = 2_001;"],
  no_approval_is_needed: ["deciding", "approved.map(Question::Decide)", "Some(Question::Decide(approved.unwrap_or_else(|| Decision { message: settle.message.clone(), session: settle.session.clone(), attempt: settle.attempt.clone(), action: settle.action, seen: 0 })))"],
  anybody_can_write_the_approval: ["admin", "!found.is_file() || !is_only_of(self.owner, &found)", "!found.is_file() || found.uid() != self.owner"],
  any_message_is_approved: ["decision", "(found.settle() == *settle).then_some(found)", "{ let mine = Decision { message: settle.message.clone(), ..found }; (mine.settle() == *settle).then_some(mine) }"],
  any_session_is_approved: ["decision", "(found.settle() == *settle).then_some(found)", "{ let mine = Decision { session: settle.session.clone(), ..found }; (mine.settle() == *settle).then_some(mine) }"],
  any_attempt_is_approved: ["decision", "(found.settle() == *settle).then_some(found)", "{ let mine = Decision { attempt: settle.attempt.clone(), ..found }; (mine.settle() == *settle).then_some(mine) }"],
  any_answer_is_approved: ["decision", "(found.settle() == *settle).then_some(found)", "{ let mine = Decision { action: settle.action, ..found }; (mine.settle() == *settle).then_some(mine) }"],
  the_approval_forgets_what_was_shown: ["decision", "(found.settle() == *settle).then_some(found)", "(found.settle() == *settle).then_some(Decision { seen: u32::MAX, ..found })"],
  ono_settles_without_a_password: ["prompt", "if !machine.asks_for_a_password()? {", "if false {"],
  an_older_worker_is_asked: ["deciding", "                self.questions.is_known,\n", "                true,\n"],
  onod_does_not_wait_for_the_hello: ["daemon", "    if !watch_for_hello(shared, watcher, is_worth_it)? || !has_time() {", "    if !has_time() {"],
  the_last_worker_counts_for_the_next: ["deciding", "self.questions.is_known = false;", ""],
  a_lost_connection_is_a_yes: ["deciding", "\"the connection to the worker broke, so it is not known whether the prompt was settled: run this again\"", "return Ok(Told::Settled)"],
  a_lost_connection_is_a_no: ["deciding", "\"the connection to the worker broke, so it is not known whether the prompt was settled: run this again\"", "\"Nobody has to decide about this prompt any more.\""],
  a_question_outlasts_its_connection: ["deciding", "for posed in self.questions.posed.values_mut() {", "for posed in self.questions.posed.values_mut() {\n            posed.is_sent = false;\n            continue;"],
  a_decision_goes_out_unasked: ["deciding", "self.questions.posed.insert(request.clone(), posed);", "if matches!(posed.question, Question::Decide(_)) {\n            let unasked = Posed { question: posed.question.clone(), is_sent: false, told: None };\n            self.questions.posed.insert(new_id()?, unasked);\n        }\n        self.questions.posed.insert(request.clone(), posed);"],
  a_decision_goes_out_twice: ["outgoing", "Question::Decide(decision) => Own::Decide { request, decision },", "Question::Decide(decision) => {\n                    self.queue.push_back(Own::Decide { request: request.clone(), decision: decision.clone() }.into());\n                    Own::Decide { request, decision }\n                }"],
  two_decisions_go_out_unasked: ["deciding", "self.questions.posed.insert(request.clone(), posed);", "if matches!(posed.question, Question::Decide(_)) {\n            for _ in 0..2 {\n                let unasked = Posed { question: posed.question.clone(), is_sent: false, told: None };\n                self.questions.posed.insert(new_id()?, unasked);\n            }\n        }\n        self.questions.posed.insert(request.clone(), posed);"],
  a_stray_collides_with_given_up: ["deciding", "self.questions.posed.insert(request.clone(), posed);", "if matches!(posed.question, Question::Decide(_)) {\n            if self.questions.posed.contains_key(\"__mutant_saw_decide\") {\n                let unasked = Posed { question: posed.question.clone(), is_sent: false, told: None };\n                self.questions.posed.insert(new_id()?, unasked);\n            } else {\n                let marker = Posed { question: posed.question.clone(), is_sent: true, told: Some(Err(String::new())) };\n                self.questions.posed.insert(\"__mutant_saw_decide\".into(), marker);\n            }\n        }\n        self.questions.posed.insert(request.clone(), posed);"],
  an_independent_stray_is_posed_in_engine: ["connection", "self.outgoing().greeted(engine, &features);", "self.outgoing().greeted(engine, &features);\n                if self.epoch == 2 {\n                    let _ = engine.pose(crate::engine::Question::Decide(crate::decision::Decision {\n                        message: \"Build\".into(),\n                        session: \"Builder\".into(),\n                        attempt: \"First\".into(),\n                        action: ono_harnesses::event::SettleAction::Read,\n                        seen: 0,\n                    }));\n                }"],
  an_independent_stray_is_queued_by_hands: ["connection", "self.outgoing().greeted(engine, &features);", "if self.epoch == 2 {\n                    let _ = engine.pose(crate::engine::Question::Decide(crate::decision::Decision {\n                        message: \"Build\".into(),\n                        session: \"Builder\".into(),\n                        attempt: \"First\".into(),\n                        action: ono_harnesses::event::SettleAction::Read,\n                        seen: 0,\n                    }));\n                }\n                self.outgoing().greeted(engine, &features);"],
  any_answer_will_do: ["deciding", "self.questions.posed.get_mut(request)", "self.questions.posed.values_mut().next()"],
  ono_uses_an_approval_before_it_refuses: ["prompt", "if !machine.asks_for_a_password()? {", "if pass_on(state, &Decision::new(prompt, action).settle())? {\n        return Ok(settled(action));\n    }\n    if !machine.asks_for_a_password()? {"],
  // drive/resting.spock
  a_rest_counts_as_work: ["table", "(is_over || rests(&state.records, state.doubt))", "is_over"],
  counted_tasks_are_never_a_rest: ["kinds", "Some(Status::RestingBeside { tasks }) => are_jobs(records, *tasks),", "Some(Status::RestingBeside { .. }) => false,"],
  a_subagent_counts_as_a_job: ["kinds", "if !is_job(id) {", "if false {"],
  a_task_without_a_record_counts_as_a_job: ["kinds", "jobs >= tasks", "true"],
  an_unknown_task_keeps_the_turn_going: ["table", "has_stopped(&previous.records, previous.doubt)", "rests(&previous.records, previous.doubt)"],
  a_prompt_joins_the_resting_turn: ["table", "let is_over = was_resting || state.went_on;", "let is_over = false;"],
  the_turn_that_went_on_takes_the_prompt: ["table", "let is_over = was_resting || state.went_on;", "let is_over = was_resting;"],
  a_job_ends_the_turn: ["table", "Some(Lifecycle::Continued { turn })", "{ drop(turn); Some(end_turn(state, Outcome::Completed, inputs)) }"],
  going_on_is_not_told: ["table", "Some(Lifecycle::Continued { turn })", "{ drop(turn); None }"],
  a_notice_leaves_the_rest_open: ["input", "if !s.ended && (prompt.is_some() || by_itself) {", "if !s.ended && prompt.is_some() {"],
  a_failed_read_counts_as_read: ["input", "let is_read = read.is_ok();", "let is_read = true;"],
  a_doubt_is_never_settled: ["input", "s.observe(Observation::Checked, clock)", "Ok(())"],
  going_on_is_never_forgotten: ["input", "(s.doubt_due, s.went_on) = (None, false)", "s.doubt_due = None"],
  a_kept_prompt_is_linked: ["input", "let link = link && !self.queued;", ""],
  ready_is_not_said_again: ["status", "self.gate &= !takes_back_ready(&events);", "();"],
  the_same_report_stays_as_it_was_read: ["status", "&& !harness::is_same(r, old)", ""],
  a_tab_with_shells_is_closed: ["rest", "if s.rests() {", "if s.rests() {\n            return Ok(None);\n        }\n        if false {"],
  a_stop_does_not_wait_for_the_hook: ["input", "self.went_on || self.doubt == Some(Doubt::Any)", "self.doubt == Some(Doubt::Any)"],
  a_stop_does_not_wait_after_a_failed_read: ["input", "self.went_on || self.doubt == Some(Doubt::Any)", "self.went_on"],
  work_does_not_start_the_time_anew: ["status", "if next.went_on || next.doubt == Some(Doubt::Any) {", "if next.went_on {"],
  nor_does_work_that_the_read_finds: ["input", "if self.session(id)?.doubt_due.is_some_and(|due| now < due) {", "if false {"],
  work_before_the_hook_is_forgotten: ["input", "std::mem::take(&mut self.ran_unexplained) && !self.queued", "false"],
  a_hook_looks_twice: ["input", "Some(read) => read,", "Some(_) => self.checked_read(id, tab, clock, deadline)?,"],
  a_job_gets_the_turn_of_a_prompt: ["input", "if !by_itself || s.harness == Harness::Claude && !s.queued {", "if !by_itself {"],
  a_refused_text_is_typed_over: ["input", "self.refused = true;\n                self.refused_look_at", "self.refused_look_at"],
  a_person_gets_the_turn_of_a_prompt: ["input", "s.expecting = None;", "s.expecting = s.expecting.take().filter(|_| !by_itself);"],
  a_draft_outlasts_the_work_after_it: ["status", "Lifecycle::Continued { .. } => {\n                    self.sees_work();", "Lifecycle::Continued { .. } => {"],
  // Many closed tabs.
  a_tab_is_searched_for_alone: ["input", "now >= s.retry_at && !s.searched", "now >= s.retry_at"],
  searches_know_no_pause: ["status", "self.search_at = now.saturating_add(POLL_MS);", "self.search_at = now;"],
  a_tab_that_turns_up_is_not_read: ["status", "(s.searched, s.retry_at) = (false, now);", "(s.searched, s.retry_at) = (true, now);"],
  one_answer_speaks_for_all: ["status", "if !absent.contains(tab)", "if absent.is_empty()"],
  // Hooks that onod gets to late.
  onod_looks_when_it_gets_to_the_hook: ["caller", "    let Caller(chain) = caller;\n    if chain.is_empty() {\n        return Err(Refusal::Unidentified);\n    }\n    let mut programs", "    let now = caller.0.first().filter(|a| a.process.is_running()).map(|a| Caller::of(a.process)).unwrap_or_default();\n    let Caller(chain) = &now;\n    if chain.is_empty() {\n        return Err(Refusal::Unidentified);\n    }\n    let mut programs"],
  a_late_hook_never_counts: ["input", "let credited = s.credited_by(prompt);", "let credited: Vec<Unresolved> = vec![];"],
  a_late_hook_frees_the_tab: ["input", "self.update(id, |s| s.confirmation(report, false, clock.awake_ms()))?;\n            }\n        }\n        Ok(true)", "self.update(id, |s| { s.slot = Slot::Free; Ok(()) })?;\n            }\n        }\n        Ok(true)"],
  a_turn_that_ran_proves_the_turn: ["input", "                    s.ran_unexplained = false;\n                }\n                // The agent has the message of the next attempt already.", "                }\n                // The agent has the message of the next attempt already."],
  a_late_hook_is_linked: ["input", "self.update(id, |s| s.confirmation(report, false, clock.awake_ms()))?;\n            }\n        }\n        Ok(true)", "self.update(id, |s| s.confirmation(report, true, clock.awake_ms()))?;\n            }\n        }\n        Ok(true)"],
  a_hook_that_was_killed_counts: ["ipc", "            _ => Patience::Gone,", "            _ => Patience::GaveUp,"],
  every_late_hook_counts: ["daemon", "if !engine.late_hook(caller, harness, event, payload)? {", "if engine.hook(caller, harness, event, payload).is_err() {"],
  // A late prompt from the daemon that Codex tabs share.
  a_late_prompt_of_the_daemon_never_counts: ["engine", "[id] => id.to_owned(),", "[id] if false => id.to_owned(),"],
  a_late_prompt_asks_the_tie: ["engine", "[id] => id.to_owned(),", "[id] if self.ties.get(&parsed.conversation.id).is_none_or(|tied| tied.as_str() == id) => id.to_owned(),"],
  a_late_prompt_ties: ["engine", "        Ok(counted)\n    }", "        if counted && matches!(caller::session_of(caller, &self.roots), Err(Refusal::OtherCodex)) {\n            self.tie(&parsed.conversation.id, &id)?;\n        }\n        Ok(counted)\n    }"],
  a_marker_of_two_tabs_counts_for_one: ["engine", "[id] => id.to_owned(),", "[id, ..] => id.to_owned(),"],
  // What frees a tab after a turn.
  a_turn_while_onod_waits_is_forgotten: ["status", "self.freeing.worked = self.is_held() || self.has_entered();", "self.freeing.worked = self.is_held();"],
  giving_up_forgets_the_turn: ["mod", "turned: self.freeing.turned,", "turned: false,"],
  a_turn_before_the_last_enter_counts: ["input", "// A turn from before this Enter was not the one of this text.\n                        s.freeing = Freeing::default();", "();"],
  a_late_prompt_forgets_the_turn: ["input", "s.freeing = freeing;", "();"],
  a_late_prompt_is_never_looked_at: ["input", "Slot::Submitted { .. } => self.tend_held(id, tab, clock),", "Slot::Submitted { .. } => Ok(()),"],
  any_end_of_a_turn_frees_the_tab: ["status", "std::mem::take(&mut self.freeing.worked) && *outcome == Outcome::Completed", "std::mem::take(&mut self.freeing.worked)"],
  giving_up_forgets_the_work_before: ["mod", "worked: self.freeing.worked || still_works,", "worked: still_works,"],
  the_next_attempt_keeps_the_turn: ["input", "// What freed the tab of the attempt before says nothing about this one.\n            s.freeing = Freeing::default();", "();"],
  // Orchestrator autocompact policy.
  wire_beats_early: ["engine", "let role = self.early.get(id).map(|a| a.role).or(open.role);", "let role = open.role.or_else(|| self.early.get(id).map(|a| a.role));"],
  orchestrator_guard_removed: ["engine", "(role == Some(Role::Orchestrator)).then_some(ORCHESTRATOR_AUTOCOMPACT_TOKENS);", "Some(ORCHESTRATOR_AUTOCOMPACT_TOKENS);"],
  non_orchestrator_leaks_env: ["agy", "None => command.env_remove(\"AGY_CLI_AUTO_COMPACT_OVERRIDE\"),", "None => command,"],
  // WebSocket reads and backpressure.
  drops_on_interrupt: ["worker", "Err(Error::Io(e)) if e.kind() == io::ErrorKind::Interrupted => continue,", ""],
  say_ignores_blocked: ["connection", "        if send(Some(text))? {\n            return Ok(true);\n        }", "        let _ = send(Some(text))?;"],
  // The start of an `agy` tab.
  an_idle_ends_the_turn_at_once: ["table", "(_, Some(Status::Idle)) | (Start::Bare, _) => return ControlFlow::Break(None),", "(Start::Bare, _) => return ControlFlow::Break(None),"],
  an_idle_without_a_turn_opens_the_gate: ["table", "&& state.start.is_none()", "&& (state.start.is_none() || matches!(state.turn, Turn::Closed))"],
  the_gate_opens_during_the_hold: ["table", "&& state.start.is_none()", "&& (state.start.is_none() || !matches!(state.turn, Turn::Closed))"],
  a_starting_tab_is_typed_into: ["mod", "if self.start.is_some() {", "if false {"],
  a_working_does_not_end_the_start: ["table", "(Start::Sending, Some(Status::Working)) => None,", "(Start::Sending, Some(Status::Working)) => Some(start),"],
  a_question_forgets_the_idle: ["table", "        _ => Some(start),\n    };", "        (Start::Sending, Some(Status::Blocked { .. })) => Some(Start::Prompted),\n        _ => Some(start),\n    };"],
  an_end_without_a_working_is_dropped: ["table", "(_, Some(Status::Done)) => Outcome::Completed,", "(_, Some(Status::Done)) if !matches!(state.turn, Turn::Closed) => Outcome::Completed,"],
  a_block_applies_the_hold: ["table", "(_, Some(Status::Done)) => Outcome::Completed,", "(_, Some(Status::Done)) => Outcome::Completed,\n        (Start::Sending, Some(Status::Blocked { .. })) if !matches!(state.turn, Turn::Closed) => Outcome::Interrupted,"],
  a_removal_ends_the_start: ["status", "self.start = next.start;", "self.start = next.start.filter(|_| main(&self.records).is_some());"],
  an_exit_applies_the_hold: ["table", "(state, vec![ended])", "let cut = Lifecycle::TurnEnded { turn: \"cut\".into(), outcome: Outcome::Interrupted, subagents: crate::event::Subagents::Unknown, asked: false, cause: None };\n    (state, if was_prompted { vec![cut, ended] } else { vec![ended] })"],
  an_exit_forgets_the_launch_prompt: ["table", "!was_read(state.tab) || was_prompted;", "!was_read(state.tab);"],
  a_stop_is_spent_on_the_start: ["input", "            || s.start.is_some()\n", "\n"],
  a_start_has_no_deadline: ["status", "self.start_due = Some(clock.awake_ms().saturating_add(START_MS));", "self.start_due = None;"],
  a_lost_prompt_is_not_told: ["table", "state.start.take() == Some(Start::Sending);", "state.start.take() == Some(Start::Sending) && !matches!(state.turn, Turn::Closed);"],
  a_lost_prompt_was_interrupted: ["table", "is_lost.then(|| end_turn(&mut state, Outcome::Unknown, inputs))", "is_lost.then(|| end_turn(&mut state, Outcome::Interrupted, inputs))"],
  a_deadline_does_not_look: ["input", "let read = self.checked_read(id, tab, clock, now.saturating_add(READ_MS))?;\n        let s = self.session(id)?;\n        if s.closing || s.ended || s.start_due", "let read = Ok::<(), Unread>(());\n        let s = self.session(id)?;\n        if s.closing || s.ended || s.start_due"],
  a_deadline_needs_no_answer: ["input", "if read.is_err() {\n            let later", "if false {\n            let later"],
  a_deadline_overtakes_its_own_read: ["input", " || s.start_due != Some(due)", ""],
  a_deadline_asks_again_after_a_removal: ["input", "s.start_due != Some(due)", "(s.start_due != Some(due) && !matches!(read, Err(Unread::NoStatus)))"],
  a_deadline_is_that_of_an_earlier_report: ["status", "} else if is_read_anew || now != before {", "} else if is_read_anew || self.start_due.is_none() {"],
  any_record_moves_the_deadline: ["status", "} else if is_read_anew || now != before {", "} else if true {"],
  a_deadline_from_before_a_gap_counts: ["status", "} else if is_read_anew || now != before {", "} else if is_read_anew && self.start_due.is_none() || now != before {"],
  a_gap_leaves_no_deadline: ["status", "if !waits {", "if !waits || is_read_anew {"],
  a_restart_forgets_the_start: ["mod", "#[serde(default)]\n    start: Option<Start>,", "#[serde(skip)]\n    start: Option<Start>,"],
  an_idle_from_a_gap_is_not_held: ["table", "= starting(state, now.as_ref(), &inputs) {", "= if now == Some(Status::Idle) { ControlFlow::Continue(()) } else { starting(state, now.as_ref(), &inputs) } {"],
  a_start_without_a_prompt_is_held: ["kinds", "None => Self::Bare,", "None => Self::Prompted,"],
  a_start_without_a_prompt_has_a_turn: ["table", "(_, Some(Status::Idle)) | (Start::Bare, _) => return ControlFlow::Break(None),", "(_, Some(Status::Idle)) => return ControlFlow::Break(None),"],
  a_question_while_loading_has_a_turn: ["table", "(_, Some(Status::Idle)) | (Start::Bare, _) => return ControlFlow::Break(None),", "(_, Some(Status::Idle)) => return ControlFlow::Break(None),\n        (Start::Bare, now) if !matches!(now, Some(Status::Blocked { .. })) => return ControlFlow::Break(None),"],
  other_harnesses_are_held: ["kinds", "(harness == Harness::Agy).then_some(start)", "Some(start)"],
  // ─── park.spock
  missing_crons_count_as_none: ["claude", "crons.is_some_and(Vec::is_empty)", "crons.is_none_or(Vec::is_empty)"],
  missing_jobs_count_as_none: ["claude", "jobs == Some(true) && crons", "jobs != Some(false) && crons"],
  a_stop_beside_a_job_leaves_nothing_behind: ["claude", "jobs == Some(true) && crons", "jobs.is_some() && crons"],
  a_late_stop_writes_an_entry: ["engine", "        let (Some(prompt), Moment::Prompt | Moment::Start) = (&parsed.prompt, &parsed.moment)", "        if parsed.hook.left_nothing() && let Ok(id) = caller::session_of(caller, &self.roots) {\n            let id = id.to_owned();\n            let sighting = Sighting::new(harness, &parsed.conversation, &parsed.moment, None);\n            self.log.see(&id, sighting.as_ref())?;\n            self.log.note_stop(&id, true)?;\n        }\n        let (Some(prompt), Moment::Prompt | Moment::Start) = (&parsed.prompt, &parsed.moment)"],
  an_entry_counts_for_any_conversation: ["park", "stop.conversation == conversation.id && self", "self"],
  a_stop_beside_a_job_leaves_the_entry: ["clean", "if session.clean_stop == stop {", "if session.clean_stop == stop || !left_nothing {"],
  a_later_file_is_not_read: ["park", "&& !later.any(|later| {", "&& !later.take(0).any(|later| {"],
  an_earlier_stop_counts: ["clean", ".filter(|stop| stop.turn == turn)", ".filter(|_| turn != \"\")"],
  a_reply_since_does_not_matter: ["park", "            && !lines.replied_after(stop.place)\n", "\n"],
  an_unknown_format_says_nothing_was_written: ["park", "lines.replied_by(stop.place)\n", "true\n"],
  an_unfinished_line_is_no_reason: ["tab", "if last_end(file, self.at, length)? != length {", "if false {"],
  a_file_that_cannot_be_read_is_no_reason: ["park", "Err(e) => Some(format!(\"{} cannot be read: {e}\", path.display())),", "Err(_) => None,"],
  a_durable_cron_is_closed: ["park", "Ok(found) if found.tasks.is_empty() => None,", "Ok(_) => None,"],
  a_choice_is_forgotten: ["park", "if let Some(choice) = chosen {", "if let Some(choice) = chosen.filter(|_| false) {"],
  a_large_conversation_is_closed: ["park", "Some(size) if size >= LARGE => {", "Some(size) if size == u64::MAX => {"],
  a_held_summary_is_closed: ["park", "Ok(false) => None,\n        Ok(true) => Some(", "Ok(_) => None,\n        Ok(true) => Some("],
  a_moved_transcript_is_lost: ["park", "parts.iter().rev().filter(|other| other.file == Some(id))", "parts.iter().rev().filter(|other| std::ptr::eq(*other, part))"],
  the_sequence_is_not_compared: ["parking", "if session.sequence() > park.after {", "if false {"],
  a_draft_is_closed: ["rest", "if !screen.is_empty_composer(harness) {", "if false {"],
  a_restart_forgets_the_stop: ["mod", "#[serde(default)]\n    clean_stop: Option<CleanStop>,", "#[serde(skip)]\n    clean_stop: Option<CleanStop>,"],
  a_hook_does_not_wait_for_its_tab: ["daemon", "Instant::now() + UNKNOWN_TAB;", "Instant::now();"],
  one_look_is_enough: ["parking", "if park.stage == Stage::Fresh {", "if false {"],
  a_look_in_vain_counts_as_the_first: ["parking", "if self.stage == Stage::Looked {", "if false {"],
  a_close_is_repeated_blindly: ["parking", "if park.stage == Stage::Sent {", "if false {"],
  a_tab_out_of_sight_refuses: ["parking", "Unrest::Unread | Unrest::Busy(BusyState::Closing | BusyState::RexUnavailable) => {", "Unrest::Unread | Unrest::Busy(BusyState::Closing | BusyState::RexUnavailable) if false => {"],
  a_moved_tab_counts_as_closed: ["engine", "if !ended {\n                            return Ok(None);", "if !ended && !matches!(goal, Goal::Park) {\n                            return Ok(None);"],
  a_look_says_ready: ["parking", "if let Some(reason) = engine.park_refusal(id, park)? {", "if let Some(reason) = engine.park_refusal(id, park)? {\n            engine.log.hold_for_restart(id, true)?;\n            engine.log.hold_for_restart(id, false)?;"],
  a_process_by_hand_is_not_seen: ["engine", "                Ok(None) => {}\n                Ok(Some(pid)) => {", "                Ok(_) => {}\n                Ok(Some(pid)) => {"],
  a_record_outlasts_its_process: ["parked", "started(record.pid).is_some_and(is_its_own)", "started(record.pid).is_some_and(|at| is_its_own(at) || true)"],
  records_that_cannot_be_read_are_none: ["engine", "                Err(e) => {\n                    return Err(format!(\n                        \"cannot tell whether its conversation is open elsewhere", "                Err(_) => {}\n                Err(e) => {\n                    return Err(format!(\n                        \"cannot tell whether its conversation is open elsewhere"],
};

process.chdir(resolve(import.meta.dirname, "../../.."));
const [model, fault] = process.argv.slice(2);
// A second rule with the same name would replace the first unseen.
const named = readFileSync(import.meta.filename, "utf8").split("\n  " + fault + ": [").length - 1;
if (named !== 1) throw new Error(named + " rules are called " + fault);
const [moduleName, before, after] = rules[fault];
// Cargo fingerprints workspace members by relative path. Give each
// mutation its own package and executable even when the build cache is warm.
const root = resolve("target/onod-drive/isolated", fault);
const pkg = "onod-" + fault;
const example = "drive_" + fault;
const read = path => readFileSync(path, "utf8");
function put(path, data) {
  const to = resolve(root, path);
  mkdirSync(dirname(to), { recursive: true });
  if (!existsSync(to) || read(to) !== data) writeFileSync(to, data);
}
// These are of commands of "ono" with onod, so they need a copy of both.
const isOfOno = ["settle", "approval", "record_mcp", "role_change_mcp"].includes(model);
put("Cargo.toml", read("Cargo.toml").replace(/^members = .*$/m, 'members = ["crates/onod"' + (isOfOno ? ', "crates/ono"' : "") + ']\nexclude = ["crates/ono-harnesses"]'));
put("Cargo.lock", read("Cargo.lock"));
const target = files[moduleName];
const tree = dir => readdirSync(dir, { recursive: true, withFileTypes: true })
  .filter(entry => entry.isFile()).map(entry => entry.parentPath + "/" + entry.name);
function copy(path, to = path) {
  let source = read(path);
  if (path === target) {
    if (source.split(before).length !== 2) throw new Error("stale mutation: " + fault);
    source = source.replace(before, () => after);
  }
  put(to, source);
}
const absolute = manifest => manifest.replaceAll('"../ono-', '"' + resolve("crates") + "/ono-");
let manifest = absolute(read("crates/onod/Cargo.toml"))
  .replace('name = "onod"', 'name = "' + pkg + '"');
// The driver and the harnesses must use the same copy of ono-rex.
function withRex(manifest) {
  return manifest.replace(/^ono-rex = .*$/m,
    'ono-rex = { package = "rex-' + fault + '", path = "../ono-rex" }');
}
if (moduleName === "control") {
  const rex = "crates/ono-rex";
  put(rex + "/Cargo.toml", read(rex + "/Cargo.toml")
    .replace('name = "ono-rex"', 'name = "rex-' + fault + '"') + '\n[lib]\nname = "ono_rex"\n');
  tree(rex + "/src").forEach(path => copy(path));
  manifest = withRex(manifest);
}
if (["table", "kinds", "control", "agy", "claude", "context", "tool", "tab", "parked", "signs", "codex"].includes(moduleName)) {
  const table = "crates/ono-harnesses";
  const harnesses = absolute(read(table + "/Cargo.toml"));
  put(table + "/Cargo.toml", (moduleName === "control" ? withRex(harnesses) : harnesses)
    .replace('name = "ono-harnesses"', 'name = "table-' + fault + '"') + '\n[lib]\nname = "ono_harnesses"\n');
  tree(table + "/src").forEach(path => copy(path));
  manifest = manifest.replace(/^ono-harnesses = .*$/m,
    'ono-harnesses = { package = "table-' + fault + '", path = "../ono-harnesses" }');
}
if (target.startsWith("crates/ono-handoff/")) {
  const store = "crates/ono-handoff";
  put(store + "/Cargo.toml", read(store + "/Cargo.toml")
    .replace('name = "ono-handoff"', 'name = "handoff-' + fault + '"') + '\n[lib]\nname = "ono_handoff"\n');
  tree(store + "/src").forEach(path => copy(path));
  manifest = manifest.replace(/^ono-handoff = .*$/m,
    'ono-handoff = { package = "handoff-' + fault + '", path = "../ono-handoff" }');
}
put("crates/onod/Cargo.toml", manifest + '\n[lib]\nname = "onod"\n');
tree("crates/onod/src").forEach(path => copy(path));
if (isOfOno) {
  put("crates/ono/Cargo.toml", absolute(read("crates/ono/Cargo.toml"))
    .replace('name = "ono"', 'name = "ono-' + fault + '"')
    .replace(/^onod = .*$/m, 'onod = { package = "' + pkg + '", path = "../onod" }'));
  tree("crates/ono/src").forEach(path => copy(path));
  if (model === "record_mcp" || model === "role_change_mcp") {
    const command = "ono-" + fault;
    const targetDir = resolve("target/onod-drive/build");
    const built = spawnSync("cargo", ["build", "-q", "--offline", "--manifest-path", root + "/Cargo.toml",
      "--target-dir", targetDir, "-p", command, "--bin", command], { stdio: "inherit", env: { ...process.env, RUSTFLAGS: "-Awarnings" } });
    if (built.status !== 0) process.exit(built.status ?? 1);
    const script = model === "record_mcp" ? "crates/ono/drive/record-mcp.mjs" : "crates/ono/drive/role-change-mcp.mjs";
    const result = spawnSync(process.execPath, [script, resolve(targetDir, "debug", command)], { stdio: "inherit" });
    process.exit(result.status ?? 1);
  }
  copy("crates/ono/examples/" + (model === "settle" ? "settle" : "handoff_approval") + ".rs", "crates/ono/examples/" + example + ".rs");
} else if (model === "restart_notes") {
  copy("crates/onod/examples/restart_notes.rs", "crates/onod/examples/" + example + ".rs");
} else if (model.startsWith("role_change_")) {
  copy("crates/onod/examples/role_change.rs", "crates/onod/examples/" + example + ".rs");
  copy("crates/onod/tests/common/machine.rs");
  copy("crates/onod/tests/common/rex_server.rs");
} else if (["rex_answers", "close_answers", "key_breaks"].includes(model)) {
  copy("crates/onod/examples/rex_answers.rs", "crates/onod/examples/" + example + ".rs");
  copy("crates/onod/tests/common/rex_peer.rs");
} else if (["binding", "turns", "served", "owed"].includes(model)) {
  copy("crates/onod/examples/report_status.rs", "crates/onod/examples/" + example + ".rs");
  copy("crates/onod/tests/common/machine.rs");
  copy("crates/onod/tests/common/rex_server.rs");
} else if (["stops", "turns_alone", "switches", "files", "files_alone", "steps", "closes", "resumes"].includes(model)) {
  copy("crates/onod/examples/park.rs", "crates/onod/examples/" + example + ".rs");
  copy("crates/onod/tests/common/rex_server.rs");
} else if (["asking", "asking_three_questions", "asking_one_that_only_answers", "asking_one_that_never_answers", "driven_runs", "two_waiters", "driven_runs_of_which_two_hang", "driven_runs_whose_callers_hang_up"].includes(model)) {
  copy("crates/onod/examples/handoff_adapter.rs", "crates/onod/examples/" + example + ".rs");
  copy("crates/onod/examples/handoff_adapter/asking.rs");
  copy("crates/onod/examples/handoff_adapter/runs.rs");
  copy("crates/onod/tests/common/adapters.rs");
} else if (model === "record_calls") {
  copy("crates/onod/examples/record_calls.rs", "crates/onod/examples/" + example + ".rs");
  for (const file of ["records", "machine", "rex_server", "served"]) copy("crates/onod/tests/common/" + file + ".rs");
} else if (["record_protocol", "late_history"].includes(model)) {
  copy("crates/onod/examples/" + model + ".rs", "crates/onod/examples/" + example + ".rs");
  copy("crates/onod/examples/record_protocol/peer.rs");
  copy("crates/onod/tests/common/records.rs");
  copy("crates/onod/tests/common/adapters.rs");
} else if (model === "record_link") {
  copy("crates/onod/examples/record_link.rs", "crates/onod/examples/" + example + ".rs");
  copy("crates/onod/tests/common/records.rs");
} else if (model === "inbox_link") {
  copy("crates/onod/examples/inbox_link.rs", "crates/onod/examples/" + example + ".rs");
} else if (model === "handoff_callers" || model === "nested_hooks") {
  copy("crates/onod/examples/" + model + ".rs", "crates/onod/examples/" + example + ".rs");
} else if (model === "receipt_replay") {
  copy("crates/onod/examples/receipt_replay.rs", "crates/onod/examples/" + example + ".rs");
} else if (model === "assignment_rewind" || model === "agy") {
  copy("crates/onod/examples/assignment_rewind.rs", "crates/onod/examples/" + example + ".rs");
} else if (model === "handoff_line") {
  copy("crates/onod/examples/handoff_line.rs", "crates/onod/examples/" + example + ".rs");
} else if (["handoff_reads", "a_prompt_is_out", "a_revision_is_lost"].includes(model)) {
  copy("crates/onod/examples/handoff_reads.rs", "crates/onod/examples/" + example + ".rs");
  copy("crates/onod/tests/common/records.rs");
  copy("crates/onod/tests/common/adapters.rs");
} else copy("crates/onod/examples/" + (["open", "names", "rename", "restart", "background", "resting", "many_closed", "late_hook", "freeing", "orchestrator_autocompact", "report_tool", "ws_backpressure"].includes(model) ? model : model === "launch_policy" ? "orchestrator_autocompact" : ["agy_start", "agy_waits", "agy_answers_late", "agy_asks", "a_start_without_a_prompt", "another_harness"].includes(model) ? "agy_start" : model === "beside_shells" ? "resting" : ["heard", "shared", "shared_same"].includes(model) ? "late_hook" : "drive") + ".rs", "crates/onod/examples/" + example + ".rs");
copy("crates/onod/tests/common/mod.rs");
copy("crates/onod/tests/common/family.rs");
const runArg = model === "settle" ? "daemon" : model.startsWith("role_change_") ? model.slice("role_change_".length) : model;
const build = spawnSync("cargo", ["run", "-q", "--offline", "--manifest-path", root + "/Cargo.toml",
  "--target-dir", resolve("target/onod-drive/build"), "-p", isOfOno ? "ono-" + fault : pkg, "--example", example, "--", runArg],
  { stdio: "inherit", env: { ...process.env, RUSTFLAGS: "-Awarnings" } });
process.exitCode = build.status ?? 1;
