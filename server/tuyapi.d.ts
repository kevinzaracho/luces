declare module 'tuyapi' {
  import { EventEmitter } from 'node:events';
  type Options = {
    id: string;
    key: string;
    ip?: string;
    port?: number;
    version?: string | number;
    issueGetOnConnect?: boolean;
    issueRefreshOnConnect?: boolean;
    nullPayloadOnJSONError?: boolean;
  };
  class TuyAPI extends EventEmitter {
    constructor(options: Options);
    connect(): Promise<boolean>;
    disconnect(): void;
    isConnected(): boolean;
    find(options?: { timeout?: number; all?: boolean }): Promise<boolean | unknown[]>;
    get(options?: { schema?: boolean; dps?: number; cid?: string }): Promise<unknown>;
    refresh(options?: { schema?: boolean; requestedDPS?: number[] }): Promise<unknown>;
    set(options: { dps?: number | string; set?: unknown; multiple?: boolean; data?: Record<string, unknown>; shouldWaitForResponse?: boolean }): Promise<unknown>;
  }
  export = TuyAPI;
}
