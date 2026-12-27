import { useEffect, useRef, useState } from "react";
import "./Skills.css";
import { BookOpen, FolderOpen } from "lucide-react";

type Metadata = { name: string; description: string; version: string };
type Draft = { name: string; description: string; procedure: string; base: string | null };
type Procedure = { text: string; previous?: string | null };
export type SkillData = {
  discovery: boolean;
  installed: { data: Metadata; enabled: boolean; procedure?: Procedure | null }[];
  saved?: string | null;
  available: Metadata[];
  message?: string;
  error?: string;
  review?: {
    action: "install" | "enable" | "remove" | "view" | "save" | "revise" | "rollback";
    current?: string | null;
    id: string;
    name: string;
    files: { path: string; text: string }[];
  };
};

type Props = {
  data?: SkillData;
  request: (request: Record<string, unknown>) => void;
  busy: boolean;
  draft?: string;
  onDraftConsumed?: () => void;
};

const actions = {
  install: "Install disabled",
  save: "Save disabled",
  revise: "Save disabled",
  rollback: "Restore disabled",
  enable: "Enable skill",
  remove: "Remove skill",
  view: "Close",
};

export function Skills({ data, request, busy, draft, onDraftConsumed }: Props) {
  const [edit, setEdit] = useState<Draft>();
  useEffect(() => {
    if (!draft) return;
    setEdit({ name: "", description: "", procedure: draft, base: null });
    onDraftConsumed?.();
  }, [draft, onDraftConsumed]);
  useEffect(() => {
    if (data?.saved) setEdit(undefined);
  }, [data?.saved]);
  const dialog = useRef<HTMLDialogElement>(null);
  const review = data?.review;
  useEffect(() => {
    if (review && !dialog.current?.open) dialog.current?.showModal();
  }, [review]);
  const close = () => request({ action: "list" });
  return (
    <section className="skill-page">
      <div className="line">
        <h2>Skills</h2>
        <button type="button" disabled={busy || !!edit} onClick={() => request({ action: "browse" })}>
          <FolderOpen /> Import SKILL.md
        </button>
      </div>
      <p>Enabled skills can share their descriptions and selected text with native ChatGPT. They cannot grant permissions.</p>
      {data?.error && <p role="alert" className="error">{data.error}</p>}
      {data?.message && <p role="status">{data.message}</p>}
      {data && !data.discovery && <p>Skill discovery is disabled in the current configuration.</p>}
      {edit && (
        <section className="skill-editor" aria-labelledby="edit-heading">
          <h3 id="edit-heading">{edit.base ? "Edit procedure" : "Save as skill"}</h3>
          <p>{edit.base ? "Editing version " + edit.base : "Draft from a verified task"} · Review before saving. Each new version starts disabled.</p>
          <label>
            Skill name
            <input name="name" maxLength={48} autoFocus={!edit.base} readOnly={!!edit.base}
              placeholder="health-check" value={edit.name} autoComplete="off" spellCheck={false}
              onChange={event => setEdit({ ...edit, name: event.target.value })}/>
            <small>Use lowercase words joined by hyphens.</small>
          </label>
          <label>
            Sample request
            <input name="description" maxLength={160} autoFocus={!!edit.base}
              placeholder="How is my computer doing?" value={edit.description} autoComplete="off"
              onChange={event => setEdit({ ...edit, description: event.target.value })}/>
            <small>This describes when to use the skill.</small>
          </label>
          <label>
            Procedure
            <textarea name="procedure" maxLength={2048} rows={6} value={edit.procedure}
              onChange={event => setEdit({ ...edit, procedure: event.target.value })}/>
            <small>Use plain steps with optional step numbers. Leave out private details, links, identifiers, coordinates and approval codes.</small>
          </label>
          <div className="skill-actions">
            <button className="primary" disabled={busy || !edit.name.trim() || !edit.description.trim() || !edit.procedure.trim()}
              onClick={() => request({ action: "draft", ...edit })}>Review skill</button>
            <button disabled={busy} onClick={() => setEdit(undefined)}>Discard</button>
          </div>
        </section>
      )}
      <h3>Built in</h3>
      <section className="skill-row">
        <strong>Timetable to Calendar</strong>
        <p>Use Drop timetable on Home to send a screenshot for analysis and review classes before approving Calendar changes.</p>
      </section>
      <h3>Installed</h3>
      {data?.installed.length === 0 && <p>No installed skills yet.</p>}
      {data?.installed.map(({ data: skill, enabled, procedure }) => (
        <section key={skill.name} className="skill-row">
          <div className="line">
            <strong>{skill.name}</strong>
            <small>{procedure ? "Local procedure" : "Local package"} · {skill.version} · {enabled ? "Enabled" : "Disabled"}</small>
          </div>
          <p>{procedure ? <q>{skill.description}</q> : skill.description}</p>
          <div className="skill-actions">
            <button disabled={busy} onClick={() => request({ action: "view", name: skill.name })}>
              <BookOpen /> View
            </button>
            {procedure && (
              <button disabled={busy || !!edit}
                onClick={() => setEdit({ name: skill.name, description: skill.description, procedure: procedure.text, base: skill.version })}>
                Edit
              </button>
            )}
            {procedure?.previous && (
              <button disabled={busy || !!edit}
                onClick={() => request({ action: "rollback", name: skill.name, base: skill.version })}>
                Restore {procedure.previous}
              </button>
            )}
            <button disabled={busy || !!edit || (!enabled && !data.discovery)}
              onClick={() => request({ action: enabled ? "disable" : "enable", name: skill.name })}>
              {enabled ? "Disable" : "Enable"}
            </button>
            <button disabled={busy || !!edit} onClick={() => request({ action: "remove", name: skill.name })}>
              Remove
            </button>
          </div>
        </section>
      ))}
      <h3>Available to install</h3>
      {data?.available.length === 0 && <p>All bundled skills are installed.</p>}
      {data?.available.map((skill) => (
        <section key={skill.name} className="skill-row">
          <div className="line">
            <strong>{skill.name}</strong>
            <small>{skill.version}</small>
          </div>
          <p>{skill.description}</p>
          <button disabled={busy || !!edit} onClick={() => request({ action: "example", name: skill.name })}>
            Review & install
          </button>
        </section>
      ))}
      {!data && <button disabled={busy} onClick={close}>Load skills</button>}
      {review && (
        <dialog ref={dialog} key={review.id} className="skill-review"
          aria-labelledby="skill-title" onCancel={(event) => { event.preventDefault(); close(); }}>
          <h2 id="skill-title">{review.name}</h2>
          {review.action === "install" && <p>Review the files below. Installation saves this copy locally with the skill disabled.</p>}
          {review.action === "enable" && <p>Allow native ChatGPT to receive the skill description and relevant instructions on future requests.</p>}
          {review.action === "remove" && <p>Remove this skill, its resources and any saved previous version from the local skill store?</p>}
          {review.action === "save" && <p>Check the sample request and procedure. Saving keeps this skill disabled.</p>}
          {review.current && (
            <>
              <p>This saves a new, disabled version. Only the current version will be kept for undo.</p>
              <h3>Current version</h3>
              <code>{review.current}</code>
            </>
          )}
          {review.files.map((file) => (
            <section key={file.path}>
              <h3>{review.current && "Proposed version · "}{file.path}</h3>
              <code>{file.text}</code>
            </section>
          ))}
          <footer>
            <button onClick={close} disabled={busy}>{review.action === "view" ? "Close" : "Cancel"}</button>
            {review.action !== "view" && (
              <button className="primary" disabled={busy}
                onClick={() => request({ action: "decide", id: review.id, allow: true })}>
                {actions[review.action]}
              </button>
            )}
          </footer>
        </dialog>
      )}
    </section>
  );
}
