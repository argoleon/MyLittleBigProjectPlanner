import { DOCUMENT, Injectable, computed, effect, inject, signal, untracked } from '@angular/core';
import { MatSnackBar } from '@angular/material/snack-bar';
import { TranslocoService } from '@jsverse/transloco';
import {
  Api,
  AuthService,
  MyThemes,
  PRODUCT_THEMES,
  Theme,
  ThemeChoice,
  ThemeDefault,
  ThemeList,
  ThemeLook,
  ThemeManager,
  ThemeOption,
  ThemeService,
  chooseMyTheme,
  errorTranslationKey,
  isApiProblem,
  listMyThemes,
  listThemes,
  setDefaultTheme,
} from 'ui';

/** Follows the organization's default. */
const DEFAULT_OPTION: ThemeOption = { id: 'default', group: 'product', labelKey: 'shell.theme.default' };

/** The last theme shown, so that the next page starts with it, before the API answers. */
const SHOWN_ITEM = 'mlbpp.app-theme';

interface Shown {
  readonly option: ThemeOption;
  readonly look: ThemeLook;
}

/** The option of a theme: `organization:<id>`, `personal:<id>`. */
function optionOf(group: 'organization' | 'personal', theme: Theme): ThemeOption {
  return { id: `${group}:${theme.id}`, group, name: theme.name };
}

/** The option a choice or a default names. */
export function optionIdOf(choice: ThemeChoice | ThemeDefault): string {
  return choice.themeId ? `${choice.kind}:${choice.themeId}` : choice.kind;
}

/** The choice an option stands for. */
export function choiceOf(optionId: string): ThemeChoice {
  const [kind, themeId] = optionId.split(':') as [ThemeChoice['kind'], string | undefined];
  return themeId ? { kind, themeId } : { kind };
}

/**
 * The themes of the internal application: the product's, those of the
 * organization and those of the account; what the member chose in this
 * organization, kept by the API, or else the organization's default. Shows
 * the theme chosen, and gives the theme menu its options.
 */
@Injectable({ providedIn: 'root' })
export class AppThemes implements ThemeManager {
  private readonly api = inject(Api);
  private readonly document = inject(DOCUMENT);
  private readonly theme = inject(ThemeService);
  private readonly snackBar = inject(MatSnackBar);
  private readonly transloco = inject(TranslocoService);

  private readonly organizationSignal = signal<ThemeList | null>(null);
  private readonly mineSignal = signal<MyThemes | null>(null);
  /** What is shown until the API answers. */
  private readonly shown = signal<Shown>(this.restore());

  /** The organization's themes and default, once loaded. */
  readonly organization = this.organizationSignal.asReadonly();
  /** The account's own themes and its choice, once loaded. */
  readonly mine = this.mineSignal.asReadonly();

  readonly options = computed<readonly ThemeOption[]>(() => {
    const [organization, mine] = [this.organizationSignal(), this.mineSignal()];
    if (!organization || !mine) {
      const { option } = this.shown();
      return PRODUCT_THEMES.some((p) => p.id === option.id) ? PRODUCT_THEMES : [...PRODUCT_THEMES, option];
    }
    return [
      DEFAULT_OPTION,
      ...PRODUCT_THEMES,
      ...organization.items.map((theme) => optionOf('organization', theme)),
      ...mine.items.map((theme) => optionOf('personal', theme)),
    ];
  });
  readonly selected = computed(() => {
    const mine = this.mineSignal();
    return mine && this.organizationSignal() ? optionIdOf(mine.choice) : this.shown().option.id;
  });

  private loading: Promise<void> | null = null;
  /** Looks asked, to show only the last one. */
  private asked = 0;
  /** Changes when the account is forgotten: an answer still on its way is dropped. */
  private generation = 0;

  constructor() {
    this.theme.manage(this);
    this.theme.show(this.shown().look);
    const auth = inject(AuthService);
    // Signed out: whoever signs in next, in the same page, is someone else.
    effect(() => {
      if (auth.session() === null) untracked(() => this.forget());
    });
  }

  /** Forgets the account's themes; one of its own no longer shows either. */
  private forget(): void {
    this.generation++;
    this.asked++;
    this.loading = null;
    this.organizationSignal.set(null);
    this.mineSignal.set(null);
    if (this.shown().option.group === 'personal') {
      this.keep({ option: PRODUCT_THEMES[0], look: { corners: 'round' } });
    }
  }

  /** Loads the themes, then shows the one chosen. Once: {@link reload} asks again. */
  load(): Promise<void> {
    const generation = this.generation;
    this.loading ??= this.reload().catch((error: unknown) => {
      if (generation === this.generation) this.loading = null;
      throw error;
    });
    return this.loading;
  }

  async reload(): Promise<void> {
    const generation = this.generation;
    const [organization, mine] = await Promise.all([this.api.invoke(listThemes), this.api.invoke(listMyThemes)]);
    if (generation !== this.generation) return;
    this.organizationSignal.set(organization);
    this.mineSignal.set(mine);
    await this.apply();
  }

  /** From the theme menu: shown at once, saved behind. */
  pick(id: string): void {
    this.choose(id).catch((error: unknown) => {
      const messageKey = isApiProblem(error) ? error.translationKey : errorTranslationKey('unknown');
      this.snackBar.open(this.transloco.translate(messageKey), undefined, { duration: 8000 });
    });
  }

  /** Shows the theme of an option and saves the choice; goes back if the API refuses. */
  async choose(id: string): Promise<void> {
    const before = this.mineSignal();
    if (!before) {
      // Signed out: on this device, until the account's choice is known.
      const option = PRODUCT_THEMES.find((p) => p.id === id);
      if (option) this.keep({ option, look: { corners: id === 'sharp' ? 'sharp' : 'round' } });
      return;
    }
    const choice = choiceOf(id);
    this.mineSignal.set({ ...before, choice });
    await this.apply();
    try {
      await this.api.invoke(chooseMyTheme, { body: choice });
    } catch (error) {
      this.mineSignal.update((mine) => (mine ? { ...mine, choice: before.choice } : mine));
      await this.apply();
      throw error;
    }
  }

  /** Sets the organization's default (tenant admins). */
  async setDefault(value: ThemeDefault): Promise<void> {
    const saved = await this.api.invoke(setDefaultTheme, { body: value });
    this.organizationSignal.update((list) => (list ? { ...list, default: saved } : list));
    await this.apply();
  }

  /** Shows what the choice comes to: the default, a theme of the product or a custom one. */
  private async apply(): Promise<void> {
    const [organization, mine] = [this.organizationSignal(), this.mineSignal()];
    if (!organization || !mine) return;
    const asked = ++this.asked;
    const effective: ThemeChoice = mine.choice.kind === 'default' ? organization.default : mine.choice;
    const themes = effective.kind === 'personal' ? mine.items : organization.items;
    const theme = effective.themeId ? themes.find((t) => t.id === effective.themeId) : undefined;
    if (!theme) {
      const option = PRODUCT_THEMES.find((p) => p.id === effective.kind) ?? PRODUCT_THEMES[0];
      this.keep({ option, look: { corners: option.id === 'sharp' ? 'sharp' : 'round' } });
      return;
    }
    const { customThemeVariables } = await import('ui/custom-theme');
    if (asked !== this.asked) return;
    this.keep({
      option: optionOf(effective.kind === 'personal' ? 'personal' : 'organization', theme),
      look: { corners: theme.corners, id: `${theme.id}:${theme.version}`, variables: customThemeVariables(theme) },
    });
  }

  private keep(shown: Shown): void {
    this.shown.set(shown);
    this.theme.show(shown.look);
    try {
      this.document.defaultView?.localStorage.setItem(SHOWN_ITEM, JSON.stringify(shown));
    } catch {
      // Storage disabled: the next page starts with the standard theme.
    }
  }

  private restore(): Shown {
    try {
      const stored = JSON.parse(this.document.defaultView?.localStorage.getItem(SHOWN_ITEM) ?? 'null') as Shown | null;
      if (stored?.option?.id && stored.look?.corners) return stored;
    } catch {
      // Storage disabled, or not ours: the standard theme.
    }
    return { option: PRODUCT_THEMES[0], look: { corners: 'round' } };
  }
}
