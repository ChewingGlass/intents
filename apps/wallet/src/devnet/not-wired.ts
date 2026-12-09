/// A call that waits for an API that the bunker program has not published yet.
export class NotWiredError extends Error {
  constructor(what: string) {
    super(`${what} is not wired to the bunker program yet.`);
    this.name = "NotWiredError";
  }
}
