import { useEffect, useRef } from "react";
import { BookOpen, FolderOpen } from "lucide-react";

type Metadata = { name: string; description: string; version: string };
export type SkillData = {
  discovery: boolean;
  installed: { data: Metadata; enabled: boolean }[];
  available: Metadata[];
  message?: string;
  error?: string;
  review?: {
    action: "install" | "enable" | "remove" | "view";
    id: string;
    name: string;
    files: { path: string; text: string }[];
  };
};

type Props = {
  data?: SkillData;
  request: (request: Record<string, unknown>) => void;
  busy: boolean;
};

const actions = {
  install: "Install disabled",
  enable: "Enable skill",
  remove: "Remove skill",
  view: "Close",
};

export function Skills({ data, request, busy }: Props) {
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
        <button type="button" disabled={busy} onClick={() => request({ action: "browse" })}>
          <FolderOpen /> Import SKILL.md
        </button>
      </div>
      <p>Enabled skills can share their descriptions and selected text with native ChatGPT. They cannot grant permissions.</p>
      {data?.error && <p role="alert" className="error">{data.error}</p>}
      {data?.message && <p role="status">{data.message}</p>}
      {data && !data.discovery && <p>Skill discovery is disabled in the current configuration.</p>}
      <h3>Built in</h3>
      <section className="skill-row">
        <strong>Timetable to Calendar</strong>
        <p>Use Drop timetable on Home to send a screenshot for analysis and review classes before approving Calendar changes.</p>
      </section>
      <h3>Installed</h3>
      {data?.installed.length === 0 && <p>No installed skills yet.</p>}
      {data?.installed.map(({ data: skill, enabled }) => (
        <section key={skill.name} className="skill-row">
          <div className="line">
            <strong>{skill.name}</strong>
            <small>{skill.version} · {enabled ? "Enabled" : "Disabled"}</small>
          </div>
          <p>{skill.description}</p>
          <div className="skill-actions">
            <button disabled={busy} onClick={() => request({ action: "view", name: skill.name })}>
              <BookOpen /> View
            </button>
            <button disabled={busy || (!enabled && !data.discovery)}
              onClick={() => request({ action: enabled ? "disable" : "enable", name: skill.name })}>
              {enabled ? "Disable" : "Enable"}
            </button>
            <button disabled={busy} onClick={() => request({ action: "remove", name: skill.name })}>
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
          <button disabled={busy} onClick={() => request({ action: "example", name: skill.name })}>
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
          {review.action === "remove" && <p>Remove this skill and its resources from the local skill store?</p>}
          {review.files.map((file) => (
            <section key={file.path}>
              <h3>{file.path}</h3>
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
