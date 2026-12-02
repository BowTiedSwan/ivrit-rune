#!/usr/bin/env python3
"""One bounded OpenCode request using the user's existing login; no API keys."""
import json
import os
from pathlib import Path
import shutil
import signal
import subprocess
import sys

MODEL = 'openai/gpt-6-luna'


def executable():
    configured = os.environ.get('IVRIT_OPENCODE_BIN')
    candidates = [configured] if configured else [shutil.which('opencode'), str(Path.home() / '.opencode/bin/opencode'), '/opt/homebrew/bin/opencode', '/usr/local/bin/opencode']
    for path in candidates:
        if path and os.path.isfile(path) and os.access(path, os.X_OK):
            return path
    raise RuntimeError('OpenCode was not found. Install OpenCode and sign in to OpenAI, then retry in My words.')


def parse_events(output):
    parts, session = [], None
    for line in output.splitlines():
        try:
            event = json.loads(line)
        except ValueError:
            continue
        session = event.get('sessionID', session)
        if event.get('type') == 'error':
            raise RuntimeError('OpenCode request failed: ' + json.dumps(event.get('error', {}), ensure_ascii=False)[:500])
        if event.get('type') == 'text':
            part = event.get('part', {})
            parts.append(part.get('text', ''))
    text = ''.join(parts).strip()
    if text.startswith('```'):
        text = text.split('\n', 1)[1].rsplit('```', 1)[0].strip()
    try:
        result = json.loads(text)
    except ValueError as exc:
        raise RuntimeError('OpenCode returned no valid card JSON. Check your OpenAI login/model access and retry.') from exc
    if not isinstance(result, dict):
        raise RuntimeError('OpenCode returned an invalid card object.')
    return {'content': result, 'session_id': session, 'model': MODEL}


def generate(request, timeout=180):
    workspace = Path(__file__).resolve().parent
    command = [executable(), 'run', '--model', MODEL, '--agent', 'ivrit-lexicographer',
        '--format', 'json', '--title', 'Ivrit · ' + request['surface'],
        'Prepare this one learner card. Input data:\n' + json.dumps(request, ensure_ascii=False)]
    env = dict(os.environ)
    # OpenCode resolves its location from PWD; subprocess cwd alone leaves the
    # parent's PWD intact (e.g. Finder's home folder or this app's project root).
    env['PWD'] = str(workspace)
    env.pop('OPENCODE_SESSION_ID', None)
    # Config is project-local; credentials remain owned by OpenCode.
    process = subprocess.Popen(command, cwd=workspace, env=env, stdout=subprocess.PIPE,
        stderr=subprocess.PIPE, text=True, start_new_session=True)
    try:
        stdout, stderr = process.communicate(timeout=timeout)
    except subprocess.TimeoutExpired:
        os.killpg(process.pid, signal.SIGTERM)
        try:
            process.communicate(timeout=5)
        except subprocess.TimeoutExpired:
            os.killpg(process.pid, signal.SIGKILL)
            process.communicate()
        raise RuntimeError('OpenCode timed out after 3 minutes. Your word is saved; retry in My words.')
    if process.returncode:
        # OpenCode emits structured provider failures on stdout, not stderr.
        if stdout.strip():
            parse_events(stdout)
        raise RuntimeError('OpenCode could not prepare this word: ' + (stderr.strip()[-600:] or 'Check your OpenAI login/model access.'))
    return parse_events(stdout)


if __name__ == '__main__':
    try:
        request = json.load(sys.stdin)
        print(json.dumps(generate(request), ensure_ascii=False))
    except Exception as exc:
        print(str(exc), file=sys.stderr)
        sys.exit(1)
