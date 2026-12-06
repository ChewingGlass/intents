// The reads that a caller starts in one task go to the service in one `POST /v1/reads`.

import {
  type BatchedAnswer,
  type BatchedRead,
  type ReadsAnswer,
  ServiceError,
} from "@sdp/intents-client/service";

export type AnsweredRead = Exclude<BatchedAnswer, { error: unknown }>;

/// A read waiting for its batch, and how its caller hears the answer.
interface Queued {
  read: BatchedRead;
  settle: (answer: BatchedAnswer | Error) => void;
}

/// The service takes at most this many reads in one batch.
const MAX_BATCH_READS = 100;

const missingAnswer = () => new Error("the service answered fewer reads than it was sent");
const asError = (error: unknown) => (error instanceof Error ? error : new Error(String(error)));

export class ReadBatch {
  private queued: Queued[] = [];

  constructor(
    private readonly service: { reads: (reads: BatchedRead[]) => Promise<ReadsAnswer> }
  ) {}

  /// The outputs of one read in the next batch. A read's own error fails as a service call fails.
  async read(read: BatchedRead): Promise<AnsweredRead> {
    const answer = await this.batched(read);
    if ("error" in answer)
      throw new ServiceError(0, answer.error.code, answer.error.message, answer.error.details);

    return answer;
  }

  private batched(read: BatchedRead): Promise<BatchedAnswer> {
    if (this.queued.length === 0) setTimeout(() => this.sendQueued(), 0);

    return new Promise((resolve, reject) => {
      this.queued.push({
        read,
        settle: (answer) => (answer instanceof Error ? reject(answer) : resolve(answer)),
      });
    });
  }

  private sendQueued() {
    const sent = this.queued;
    this.queued = [];

    for (let at = 0; at < sent.length; at += MAX_BATCH_READS) {
      void this.sendBatch(sent.slice(at, at + MAX_BATCH_READS));
    }
  }

  private async sendBatch(batch: Queued[]) {
    try {
      const answer = await this.service.reads(batch.map((entry) => entry.read));
      for (const [index, entry] of batch.entries())
        entry.settle(answer.reads[index] ?? missingAnswer());
    } catch (error) {
      for (const entry of batch) entry.settle(asError(error));
    }
  }
}
