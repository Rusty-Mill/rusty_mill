// Reads with the token, free of the DOM so a test can drive it.
//
// The token form is one dialog: every read that needs a token while it is open
// waits on the same answer, so a read from a retired rung cannot take the form
// away from the live one.
export function makeAuth({ send, askToken, saveToken, initial }) {
  let token = initial;
  let prompting = null;

  function prompt(why) {
    prompting ??= askToken(why).finally(() => {
      prompting = null;
    });
    return prompting;
  }

  /** `send(op, args, token)` answers `{ status, ok, statusText, text }`. */
  return async function call(op, args) {
    for (;;) {
      const sent = token;
      const r = await send(op, args, sent);
      if (r.status !== 401) return r;
      // A 401 for a token since replaced is retried with the current one.
      if (sent === token) {
        token = await prompt(sent ? "That token was refused. Enter a current one." : "This board needs a token.");
        saveToken(token);
      }
    }
  };
}
