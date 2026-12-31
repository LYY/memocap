let csrf;

export class WorkbenchError extends Error {
  constructor(code, operationId, result) {
    super(code);
    this.code = code;
    this.operationId = operationId;
    this.result = result;
  }
}

export async function request(path, { query, body, signal } = {}) {
  const params = new URLSearchParams();
  for (const [key, value] of Object.entries(query ?? {})) {
    if (value != null && value !== '') params.set(key, value);
  }
  const url = `/api/${path}${params.size ? `?${params}` : ''}`;
  const headers = { 'X-Memocap-Request': '1' };
  if (body) {
    headers['Content-Type'] = 'application/json';
    headers['X-Memocap-CSRF'] = csrf;
  }
  let response;
  try {
    response = await fetch(url, {
      method: body ? 'POST' : 'GET', headers, signal, body: body && JSON.stringify(body),
      credentials: 'omit', redirect: 'error', mode: 'same-origin', cache: 'no-store',
    });
  } catch (error) {
    if (signal?.aborted) throw error;
    throw new WorkbenchError('network_error');
  }
  let result;
  try {
    result = await response.json();
  } catch (error) {
    if (signal?.aborted) throw error;
    throw new WorkbenchError('invalid_response');
  }
  if (!response.ok) throw new WorkbenchError(result.code || `http_${response.status}`, result.operation_id, result);
  return result;
}

export const pendingOperation = path => sessionStorage.getItem(`memocap-operation:${path}`);

export async function checkOperation(path) {
  const key = pendingOperation(path);
  if (!key) return null;
  try {
    const result = await request(`operations/${key}`);
    sessionStorage.removeItem(`memocap-operation:${path}`);
    return result;
  } catch {
    throw new WorkbenchError('outcome_unknown', key);
  }
}

export async function confirmOperation(path, body) {
  if (pendingOperation(path)) return checkOperation(path);
  const key = crypto.randomUUID();
  sessionStorage.setItem(`memocap-operation:${path}`, key);
  try {
    const result = await request(path, { body: { ...body, operation_id: key } });
    sessionStorage.removeItem(`memocap-operation:${path}`);
    return result;
  } catch (error) {
    if (['network_error', 'invalid_response', 'outcome_unknown'].includes(error.code)) return checkOperation(path);
    sessionStorage.removeItem(`memocap-operation:${path}`);
    throw error;
  }
}

export async function connect(signal) {
  csrf = (await request('bootstrap', { signal })).csrf;
  return request('status', { signal });
}

// A view owns its slots. Aborting fetch and checking ownership after completion
// also covers work that finished just before cancellation.
export function requests() {
  const active = new Map();
  let closed = false;
  function cancel(key) {
    active.get(key)?.abort();
    active.delete(key);
  }
  return {
    cancel,
    close() {
      closed = true;
      for (const key of active.keys()) cancel(key);
    },
    async run(key, load, success, failure) {
      if (closed) return;
      cancel(key);
      const controller = new AbortController();
      active.set(key, controller);
      const current = () => active.get(key) === controller;
      let value;
      try {
        value = await load(controller.signal);
      } catch (error) {
        if (current()) {
          active.delete(key);
          failure(error);
        }
        return;
      }
      if (current()) {
        active.delete(key);
        success(value);
      }
    },
  };
}
