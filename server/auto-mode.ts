/**
 * Un solo modo automático a la vez: Fiesta y Luz natural no pueden pisarse,
 * y cualquier comando manual corta el que esté corriendo.
 */
export type AutoMode = {
  readonly name: string;
  readonly running: boolean;
  stop(restore?: boolean): Promise<void> | void;
};

export class AutoModes {
  private modes: AutoMode[] = [];

  register<T extends AutoMode>(mode: T): T {
    this.modes.push(mode);
    return mode;
  }

  get active(): AutoMode | null {
    return this.modes.find((m) => m.running) ?? null;
  }

  /** Corta todos los modos menos el indicado. `restore` sólo aplica a los que lo soporten. */
  async stopOthers(except?: AutoMode, restore = false): Promise<string[]> {
    const stopped: string[] = [];
    for (const m of this.modes) {
      if (m !== except && m.running) {
        await m.stop(restore);
        stopped.push(m.name);
      }
    }
    return stopped;
  }
}
