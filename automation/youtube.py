"""YouTube upload: private, or (BARRACE_PUBLISH=on) private with a go-live time spread
through the day. Never changes an uploaded video, never deletes."""
import json
import os
from datetime import datetime, timedelta, timezone
from pathlib import Path

from daily import COST_THUMB, COST_VIDEO, QUOTA_WAIT, Quota, StepError, publish_on

CONFIG = Path(os.environ.get("BARRACE_CONFIG", Path.home() / ".config" / "barrace"))
SCOPES = ["https://www.googleapis.com/auth/youtube.upload"]
REAUTH = "YouTube login expired or missing: run `uv run --project automation automation/daily.py auth`"


def build_body(meta: dict, short: bool, publish_at: str | None = None) -> dict:
    title, desc = meta.get("title", "").strip(), meta.get("description", "").strip()
    if short:
        if "#shorts" not in title.lower() and len(title) <= 92:
            title += " #Shorts"
        if "#shorts" not in desc.lower():
            desc = f"{desc}\n\n#Shorts".strip()
    tags, used = [], 0
    for t in meta.get("tags", []):
        if used + len(t) + 1 > 500:
            break
        tags.append(t)
        used += len(t) + 1
    body = {"snippet": {"title": title[:100], "description": desc[:5000], "tags": tags,
                        "categoryId": "27"},
            "status": {"privacyStatus": "private", "selfDeclaredMadeForKids": False}}
    if publish_at:  # YouTube makes it public at this time (it must be private until then)
        body["status"]["publishAt"] = publish_at
    loc = localizations(meta.get("localizations"), desc, short)
    if loc:  # viewers whose YouTube language is one of these see the translated title
        body["snippet"]["defaultLanguage"] = "en"
        body["localizations"] = loc
    return body


LANGS = ("de", "fr", "it", "es", "nl", "pl")  # the biggest European audiences


def localizations(raw, default_desc: str, short: bool) -> dict:
    """Clean {lang: {"title", "description"?}} from metadata.json: known languages only,
    a title is required, the description falls back to the English one."""
    out = {}
    for lang, v in (raw.items() if isinstance(raw, dict) else []):
        if lang not in LANGS or not isinstance(v, dict):
            continue
        t = " ".join(str(v.get("title") or "").split())
        if not t:
            continue
        if short and "#shorts" not in t.lower() and len(t) <= 92:
            t += " #Shorts"
        d = str(v.get("description") or "").strip() or default_desc
        out[lang] = {"title": t[:100], "description": d[:5000]}
    return out


def _need(d: Path, quota, units: int) -> None:
    """Stop (not fail) when today's quota can't cover `units`; the run holds the upload."""
    if quota is not None and quota.left() < units:
        (d / QUOTA_WAIT).write_text(f"needs {units}, {quota.left()} left on {quota.day}\n")
        raise StepError(f"waiting for YouTube quota ({quota.left()} of {quota.limit} units left today)")


PUBLISH_FIRST, PUBLISH_LAST = 8, 23  # local hours a video may go live


class Schedule:
    """Go-live times for new uploads: the next free slot BARRACE_PUBLISH_EVERY hours
    (default 3) after the last one given out, at least an hour from now, on the hour,
    between 08:00 and 23:00 local time. The last slot is kept in videos/.publish.json."""

    def __init__(self, root: Path, now: datetime | None = None):
        self.path = root / "videos" / ".publish.json"
        self.now = (now or datetime.now()).astimezone()
        self.every = timedelta(hours=max(1, int(os.environ.get("BARRACE_PUBLISH_EVERY", "3"))))

    def next(self) -> str:
        t = self.now + timedelta(hours=1)
        if t.minute or t.second or t.microsecond:
            t = t.replace(minute=0, second=0, microsecond=0) + timedelta(hours=1)
        try:
            last = datetime.fromisoformat(json.loads(self.path.read_text())["last"])
            t = max(t, last.astimezone(self.now.tzinfo) + self.every)
        except (FileNotFoundError, ValueError, KeyError, TypeError):
            pass
        if t.hour < PUBLISH_FIRST:
            t = t.replace(hour=PUBLISH_FIRST)
        elif t.hour > PUBLISH_LAST:
            t = (t + timedelta(days=1)).replace(hour=PUBLISH_FIRST)
        self.path.parent.mkdir(parents=True, exist_ok=True)
        self.path.write_text(json.dumps({"last": t.isoformat()}))
        return t.astimezone(timezone.utc).strftime("%Y-%m-%dT%H:%M:%SZ")


def upload_all(d: Path, yt, quota=None, kinds=None, schedule=None) -> dict:
    """Upload the made formats (default: daily.formats(d), i.e. the Short only unless
    BARRACE_MAIN=on), plus the main's thumbnail, resuming from upload.json. With
    `quota`, never starts a call the day's remaining units can't cover. With
    `schedule` (a callable giving a UTC go-live time), each upload is scheduled and
    the time is kept in upload.json as `<kind>_at`."""
    from daily import formats
    meta = json.loads((d / "metadata.json").read_text())
    state_path = d / "upload.json"
    state = json.loads(state_path.read_text()) if state_path.exists() else {}
    keys = [k for k in (kinds or formats(d)) if k in meta]
    for key in keys:
        if not state.get(key):
            _need(d, quota, COST_VIDEO)
            at = schedule() if schedule else None
            state[key] = yt.insert(d / "out" / f"{key}.mp4",
                                   build_body(meta[key], key == "short", at))
            if at:
                state[f"{key}_at"] = at
            state_path.write_text(json.dumps(state))
            if quota is not None:
                quota.spend(COST_VIDEO)
    if "main" in keys and not state.get("thumbnail"):
        _need(d, quota, COST_THUMB)
        yt.set_thumbnail(state["main"], d / "out" / "thumb.png")
        state["thumbnail"] = True
        state_path.write_text(json.dumps(state))
        if quota is not None:
            quota.spend(COST_THUMB)
    return state


def load_credentials():
    from google.auth.exceptions import RefreshError
    from google.auth.transport.requests import Request
    from google.oauth2.credentials import Credentials

    token = CONFIG / "youtube_token.json"
    if not token.exists():
        raise StepError(REAUTH)
    creds = Credentials.from_authorized_user_file(str(token), SCOPES)
    if not creds.valid:
        try:
            creds.refresh(Request())
        except RefreshError as e:
            raise StepError(f"{REAUTH} ({e})") from e
        token.write_text(creds.to_json())
    return creds


class YouTube:
    def __init__(self):
        from googleapiclient.discovery import build
        self.api = build("youtube", "v3", credentials=load_credentials(), cache_discovery=False)

    def insert(self, path: Path, body: dict) -> str:
        from googleapiclient.http import MediaFileUpload
        from googleapiclient.errors import HttpError
        parts = "snippet,status" + (",localizations" if body.get("localizations") else "")
        req = self.api.videos().insert(part=parts, body=body,
                                       media_body=MediaFileUpload(str(path), chunksize=-1,
                                                                  resumable=True))
        resp = None
        if body.get("localizations"):
            try:  # translations are a bonus: a rejected one must not cost the upload
                _, resp = req.next_chunk()
            except HttpError as e:
                if e.resp.status != 400:
                    raise
                plain = {**body, "snippet": {k: v for k, v in body["snippet"].items()
                                             if k != "defaultLanguage"}}
                plain.pop("localizations")
                return self.insert(path, plain)
        while resp is None:
            _, resp = req.next_chunk()
        return resp["id"]

    def set_thumbnail(self, vid: str, path: Path) -> None:
        from googleapiclient.http import MediaFileUpload
        self.api.thumbnails().set(videoId=vid, media_body=MediaFileUpload(str(path))).execute()


def upload(d: Path, root: Path) -> dict:
    from googleapiclient.errors import HttpError
    quota = Quota(root)
    _need(d, quota, COST_THUMB)  # nothing at all left: don't even log in
    try:
        schedule = Schedule(root).next if publish_on(root) else None
        return upload_all(d, YouTube(), quota, schedule=schedule)
    except HttpError as e:
        raise StepError(f"YouTube API: {e}") from e


def auth() -> None:
    """One-time login. Headless machine: `ssh -L 8080:localhost:8080 <machine>` first,
    then open the printed URL in your local browser."""
    from google_auth_oauthlib.flow import InstalledAppFlow
    secret = CONFIG / "client_secret.json"
    if not secret.exists():
        raise SystemExit(f"missing {secret}: download the OAuth desktop client JSON there")
    creds = InstalledAppFlow.from_client_secrets_file(str(secret), SCOPES).run_local_server(
        port=8080, open_browser=False)
    token = CONFIG / "youtube_token.json"
    token.write_text(creds.to_json())
    token.chmod(0o600)
    print(f"saved {token}")
