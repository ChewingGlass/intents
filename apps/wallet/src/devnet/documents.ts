// The registry's listing and its documents, read once each. A published version never changes,
// so this browser keeps each document it read across reloads. The listing changes when the
// registry approves something new, so the page reads it again after a minute.

import type { ImplementationDefinition, InterfaceDefinition } from "@sdp/intents-client/service";

import { service } from "@/devnet/config";
import { interfaceDocument } from "@/devnet/interface-document";
import { serviceCall } from "@/devnet/service-call";
import { readRegistryInterfaces } from "@/devnet/verifier";

const LISTING_FRESH_MS = 60_000;

type Listing = Awaited<ReturnType<typeof service.registry>>;

let listing: { at: number; read: Promise<Listing> } | null = null;
const interfaces = new Map<string, Promise<InterfaceDefinition>>();
const implementations = new Map<string, Promise<ImplementationDefinition>>();

export function registryListing(): Promise<Listing> {
  if (listing === null || Date.now() - listing.at > LISTING_FRESH_MS) {
    const read = serviceCall(() => service.registry());
    read.catch(() => {
      listing = null;
    });
    listing = { at: Date.now(), read };
  }

  return listing.read;
}

export function interfaceDocuments(
  references: readonly string[],
  organizations: readonly string[]
): Promise<InterfaceDefinition[]> {
  const missing = [...new Set(references.filter((reference) => !interfaces.has(reference)))];
  if (missing.length > 0) {
    const fetched = readRegistryInterfaces(missing, organizations);
    for (const [index, reference] of missing.entries()) {
      const reading = fetched.then((results) => interfaceDocument(results[index]));
      reading.catch(() => interfaces.delete(reference));
      interfaces.set(reference, reading);
    }
  }

  return Promise.all(
    references.map((reference) => {
      const found = interfaces.get(reference);
      if (found === undefined) throw new Error("The requested interface is missing.");
      return found;
    })
  );
}

export function implementationDocument(
  id: string,
  version: string
): Promise<ImplementationDefinition> {
  return kept(implementations, `implementation:${id}@${version}`, () =>
    serviceCall(() => service.implementationVersion(id, version)).then(
      (published) => published.document
    )
  );
}

function kept<T>(held: Map<string, Promise<T>>, key: string, load: () => Promise<T>): Promise<T> {
  const found = held.get(key);
  if (found !== undefined) return found;

  const stored = readStored<T>(key);
  const read =
    stored === null
      ? load().then((document) => {
          writeStored(key, document);
          return document;
        })
      : Promise.resolve(stored);
  read.catch(() => held.delete(key));
  held.set(key, read);

  return read;
}

function readStored<T>(key: string): T | null {
  try {
    const text = localStorage.getItem(`document:${key}`);
    const stored: T | null = text === null ? null : JSON.parse(text);
    return stored;
  } catch {
    return null;
  }
}

function writeStored(key: string, document: unknown): void {
  try {
    localStorage.setItem(`document:${key}`, JSON.stringify(document));
  } catch {
    // A browser that blocks storage reads the document again after a reload.
  }
}
