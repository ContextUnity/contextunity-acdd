use serde_json::{Map, Value};

fn push_str_list(out: &mut String, label: &str, items: &[Value]) {
    if items.is_empty() {
        return;
    }
    out.push_str("- **");
    out.push_str(label);
    out.push_str("**:\n");
    for item in items {
        let s = item
            .as_str()
            .map(str::to_owned)
            .unwrap_or_else(|| item.to_string());
        out.push_str("  - ");
        out.push_str(&s);
        out.push('\n');
    }
}

fn render_contract_scalars(out: &mut String, obj: &serde_json::Map<String, Value>) {
    for (key, label) in [
        ("gate_id", "Gate"),
        ("proof", "Proof"),
        ("command", "Command"),
        ("call", "Call"),
        ("spec_id", "Spec"),
        ("title", "Title"),
        ("spec_path", "Spec Path"),
        ("task_ref", "Task"),
        ("target", "Target"),
    ] {
        if let Some(val) = obj.get(key) {
            let s = val
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| val.to_string());
            if !s.is_empty() {
                out.push_str(&format!("- **{label}**: {s}\n"));
            }
        }
    }
    for (key, label) in [
        ("required_skills", "Required Skills"),
        ("tools", "Tools"),
        ("scope", "Scope"),
        ("owners", "Owners"),
    ] {
        if let Some(arr) = obj
            .get(key)
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
        {
            let joined = arr
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(|s| format!("`{s}`"))
                        .unwrap_or_else(|| v.to_string())
                })
                .collect::<Vec<_>>()
                .join(", ");
            out.push_str(&format!("- **{label}**: {joined}\n"));
        }
    }
}

pub(super) fn render_contract_markdown(out: &mut String, contract: &Value) {
    let Some(obj) = contract.as_object() else {
        out.push_str(&format!("{contract}\n"));
        return;
    };
    render_contract_scalars(out, obj);
    if let Some(ps) = obj.get("proof_schema").and_then(Value::as_object) {
        out.push_str("\n### Proof Schema\n\n");
        if let Some(req_arr) = ps.get("required").and_then(Value::as_array) {
            push_str_list(out, "Required Fields", req_arr);
        }
        if let Some(fields) = ps.get("fields").and_then(Value::as_object) {
            for (fname, fdesc) in fields {
                if let Some(desc) = fdesc.as_str() {
                    out.push_str(&format!("- `{fname}`: `{desc}`\n"));
                }
            }
        }
        if let Some(task_req) = ps.get("tasks_entry_required").and_then(Value::as_array) {
            push_str_list(out, "Task Slice Required Fields", task_req);
        }
        if let Some(task_constraints) = ps.get("tasks_entry_constraints").and_then(Value::as_object)
        {
            for (cname, cdesc) in task_constraints {
                if let Some(desc) = cdesc.as_str() {
                    out.push_str(&format!("- `tasks.<task_ref>.{cname}`: `{desc}`\n"));
                }
            }
        }
    }
    if let Some(arr) = obj
        .get("checks")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        let joined = arr
            .iter()
            .filter_map(|v| v.get("check").and_then(Value::as_str))
            .map(|c| format!("`{c}`"))
            .collect::<Vec<_>>()
            .join(", ");
        if !joined.is_empty() {
            out.push_str(&format!("- **Checks**: {joined}\n"));
        }
    }
    if let Some(arr) = obj
        .get("attached_specs")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        out.push_str("\n### Attached Specs\n\n");
        for spec in arr {
            let sid = spec.get("spec_id").and_then(Value::as_str).unwrap_or("?");
            let stype = spec
                .get("spec_type")
                .and_then(Value::as_str)
                .unwrap_or("contract");
            let path = spec.get("path").and_then(Value::as_str).unwrap_or("");
            let title = spec.get("title").and_then(Value::as_str).unwrap_or("");
            out.push_str(&format!("- `{sid}` (`{stype}`, `{path}`): {title}\n"));
        }
    }
    if let Some(arr) = obj
        .get("extended_scope")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        out.push_str("- **Extended Scope**:\n");
        for entry in arr {
            let path = entry
                .get("path")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let reason = entry
                .get("reason")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if reason.is_empty() {
                out.push_str(&format!("  - `{path}`\n"));
            } else {
                out.push_str(&format!("  - `{path}` — {reason}\n"));
            }
        }
    }
    if let Some(inv) = obj.get("invariants").and_then(Value::as_object) {
        if let Some(app) = inv.get("applicable").and_then(Value::as_array) {
            push_str_list(out, "Applicable Invariants", app);
        }
        if let Some(ver) = inv.get("verified").and_then(Value::as_array) {
            push_str_list(out, "Verified Invariants", ver);
        }
    }
    for (key, label) in [("spec", "Spec Details"), ("task_spec", "Task Spec")] {
        if let Some(s) = obj
            .get(key)
            .and_then(Value::as_str)
            .filter(|s| !s.trim().is_empty())
        {
            out.push_str(&format!("\n### {label}\n\n{}\n", s.trim()));
        }
    }
    if let Some(arr) = obj
        .get("acceptance_criteria")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        out.push('\n');
        push_str_list(out, "Acceptance Criteria", arr);
    }
    if let Some(arr) = obj
        .get("subtasks")
        .and_then(Value::as_array)
        .filter(|a| !a.is_empty())
    {
        out.push_str("\n### Subtasks\n\n");
        for sub in arr {
            let sref = sub
                .get("subtask_ref")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let title = sub.get("title").and_then(Value::as_str).unwrap_or_default();
            let status = sub
                .get("status")
                .and_then(Value::as_str)
                .unwrap_or("pending");
            out.push_str(&format!("- [{status}] `{sref}`: {title}"));
            if let Some(ev) = sub
                .get("evidence")
                .and_then(Value::as_str)
                .filter(|s| !s.is_empty())
            {
                out.push_str(&format!(" — {ev}"));
            }
            out.push('\n');
        }
    }
    if let Some(contours) = obj
        .get("contours")
        .and_then(Value::as_object)
        .filter(|c| !c.is_empty())
    {
        out.push_str("\n### Contours\n");
        for (name, def) in contours {
            let desc = def
                .get("description")
                .and_then(Value::as_str)
                .unwrap_or_default();
            out.push_str(&format!("\n#### `{name}`\n"));
            if !desc.is_empty() {
                out.push_str(&format!("{desc}\n"));
            }
            if let Some(criteria) = def.get("criteria").and_then(Value::as_array) {
                for c in criteria {
                    if let Some(cs) = c.as_str() {
                        out.push_str(&format!("- {cs}\n"));
                    }
                }
            }
        }
    }
}

fn push_labeled_scalars(out: &mut String, obj: &Map<String, Value>, fields: &[(&str, &str)]) {
    for (k, label) in fields {
        if let Some(v) = obj.get(*k).filter(|v| !v.is_null()) {
            let s = v
                .as_str()
                .map(str::to_owned)
                .unwrap_or_else(|| v.to_string());
            if !s.is_empty() {
                out.push_str(&format!("- **{label}**: {s}\n"));
            }
        }
    }
}

fn push_labeled_lists(out: &mut String, obj: &Map<String, Value>, fields: &[(&str, &str)]) {
    for (k, label) in fields {
        if let Some(arr) = obj.get(*k).and_then(Value::as_array) {
            push_str_list(out, label, arr);
        }
    }
}

pub(super) fn render_slice_markdown(out: &mut String, slice: &Value) {
    let Some(obj) = slice.as_object() else {
        out.push_str(&format!("{slice}\n"));
        return;
    };
    push_labeled_scalars(
        out,
        obj,
        &[
            ("layer", "Layer"),
            ("summary", "Summary"),
            ("max_net_loc", "Max Net LOC"),
            ("verification_seam", "Verification Seam"),
        ],
    );
    push_labeled_lists(
        out,
        obj,
        &[
            ("canonical_owners", "Canonical Owners"),
            ("exported_interfaces", "Exported Interfaces"),
            ("mechanism_rules", "Mechanism Rules"),
            ("consumers", "Consumers"),
            ("edge_cases", "Edge Cases"),
            ("reference_patterns", "Reference Patterns"),
            ("negative_boundaries", "Negative Boundaries"),
            ("cited_invariants", "Cited Invariants"),
            ("global_negative_boundaries", "Global Negative Boundaries"),
        ],
    );
    for (k, label, peer_key) in [
        ("incoming_seams", "Incoming Seams", "source_task"),
        ("outgoing_seams", "Outgoing Seams", "target_task"),
    ] {
        if let Some(arr) = obj
            .get(k)
            .and_then(Value::as_array)
            .filter(|a| !a.is_empty())
        {
            out.push_str(&format!("- **{label}**:\n"));
            for s in arr {
                let peer = s.get(peer_key).and_then(Value::as_str).unwrap_or("-");
                let ctype = s
                    .get("contract_type")
                    .and_then(Value::as_str)
                    .unwrap_or("-");
                let cref = s.get("contract_ref").and_then(Value::as_str).unwrap_or("-");
                let spec = s
                    .get("specification")
                    .and_then(Value::as_str)
                    .unwrap_or_default();
                out.push_str(&format!("  - `{peer}` ({ctype}) `{cref}`: {spec}\n"));
            }
        }
    }
    if let Some(preds) = obj.get("predecessor_proofs").and_then(Value::as_object) {
        render_predecessor_proofs_markdown(out, preds);
    }
}

fn render_predecessor_proofs_markdown(out: &mut String, preds: &Map<String, Value>) {
    for (gate_name, proof_val) in preds {
        out.push_str(&format!("\n### Predecessor Proof: `{gate_name}`\n\n"));
        let Some(pobj) = proof_val.as_object() else {
            out.push_str(&format!("- {proof_val}\n"));
            continue;
        };
        push_labeled_scalars(
            out,
            pobj,
            &[
                ("blackboard_decision_id", "Blackboard Decision ID"),
                ("c2_boundary_impact", "C2 Boundary Impact"),
                ("adr_required", "ADR Required"),
            ],
        );
        push_labeled_lists(
            out,
            pobj,
            &[
                ("cited_invariants", "Cited Invariants"),
                ("cited_symbols", "Cited Symbols"),
                ("global_negative_boundaries", "Global Negative Boundaries"),
                ("ac_mapping", "AC Mapping"),
                ("sad_updates", "SAD Updates"),
            ],
        );
        if let Some(tasks) = pobj.get("tasks").and_then(Value::as_object) {
            for (tref, task_slice) in tasks {
                out.push_str(&format!("\n#### Task Slice: `{tref}`\n\n"));
                render_slice_markdown(out, task_slice);
            }
        }
        for (k, v) in pobj {
            if matches!(
                k.as_str(),
                "blackboard_decision_id"
                    | "c2_boundary_impact"
                    | "adr_required"
                    | "cited_invariants"
                    | "cited_symbols"
                    | "global_negative_boundaries"
                    | "ac_mapping"
                    | "sad_updates"
                    | "tasks"
            ) || v.is_null()
            {
                continue;
            }
            match v.as_array() {
                Some(arr) => push_str_list(out, k, arr),
                None => push_labeled_scalars(out, pobj, &[(k.as_str(), k.as_str())]),
            }
        }
    }
}
