import { describe, it, expect, vi, beforeEach } from 'vitest';
import { act, fireEvent, render, screen, waitFor, within } from '@testing-library/react';
import userEvent from '@testing-library/user-event';
import { FluentBundle, FluentResource } from '@fluent/bundle';
import { ReactLocalization, LocalizationProvider } from '@fluent/react';
import { ToastProvider } from '@/components/Toast';
import CategoryManagementScreen from '@/features/categories/CategoryManagementScreen';
import sharedFtl from '@/locales/shared.ftl?raw';
import settingsFtl from '@/locales/settings.ftl?raw';
import productsFtl from '@/locales/products.ftl?raw';
import type { CategoryDto } from '@/api/products';

const { mockListCategories, mockCreateCategory, mockUpdateCategory, mockDeleteCategory } =
  vi.hoisted(() => ({
    mockListCategories: vi.fn(),
    mockCreateCategory: vi.fn(),
    mockUpdateCategory: vi.fn(),
    mockDeleteCategory: vi.fn(),
  }));

// CAT-01: prove the session token flows through every scoped call. The
// mock preserves both args (token first) so tests can assert on them.
const TOKEN = 'mock-session-token';

vi.mock('@/contexts/WorkspaceContext', () => ({
  useWorkspace: () => ({
    sessionToken: TOKEN,
    workspaceId: 'workspace-1',
    storeId: 'store-1',
  }),
  useWorkspaceScope: () => null,
}));

vi.mock('@/api/products', () => ({
  listCategories: () => mockListCategories(),
  listCategoriesScoped: (...args: unknown[]) => mockListCategories(...args),
  createCategory: (args: unknown) => mockCreateCategory(args),
  createCategoryScoped: (sessionToken: string, args: unknown) =>
    mockCreateCategory(sessionToken, args),
  updateCategory: (args: unknown) => mockUpdateCategory(args),
  updateCategoryScoped: (sessionToken: string, args: unknown) =>
    mockUpdateCategory(sessionToken, args),
  deleteCategory: (id: string) => mockDeleteCategory(id),
  deleteCategoryScoped: (sessionToken: string, id: string) =>
    mockDeleteCategory(sessionToken, id),
}));

const bundle = new FluentBundle('en-US');
bundle.addResource(new FluentResource(sharedFtl));
bundle.addResource(new FluentResource(settingsFtl));
bundle.addResource(new FluentResource(productsFtl));
const l10n = new ReactLocalization([bundle]);

function renderScreen() {
  return render(
    <LocalizationProvider l10n={l10n}>
      <ToastProvider>
        <CategoryManagementScreen />
      </ToastProvider>
    </LocalizationProvider>,
  );
}

function makeCategory(overrides: Partial<CategoryDto> = {}): CategoryDto {
  return {
    id: 'cat-bakery',
    name: 'Bakery',
    colour: '#f97316',
    icon: 'food',
    ...overrides,
  };
}

describe('CategoryManagementScreen', () => {
  beforeEach(() => {
    mockListCategories.mockResolvedValue([]);
    mockCreateCategory.mockResolvedValue({ id: 'new-cat' });
    mockUpdateCategory.mockResolvedValue({ id: 'cat-1' });
    mockDeleteCategory.mockResolvedValue({ affected_products: 0 });
  });

  it('renders the title', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Categories')).toBeDefined());
  });

  it('renders the Add Category button', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());
  });

  it('shows loading skeleton while fetching categories', () => {
    mockListCategories.mockReturnValue(new Promise(() => {}));
    renderScreen();
    expect(document.querySelector('.cat-mgmt-loading-skeleton')).toBeDefined();
    expect(screen.queryByText('Loading categories…')).toBeNull();
  });

  it('shows empty state', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('No categories yet')).toBeDefined());
  });

  it('renders category cards with name and ID', async () => {
    mockListCategories.mockResolvedValue([
      makeCategory(),
      makeCategory({ id: 'cat-drinks', name: 'Drinks', colour: '#06b6d4' }),
    ]);
    renderScreen();
    await waitFor(() => {
      expect(screen.getByText('Bakery')).toBeDefined();
      expect(screen.getByText('Drinks')).toBeDefined();
      expect(screen.getByText('cat-bakery')).toBeDefined();
      expect(screen.getByText('cat-drinks')).toBeDefined();
    });
  });

  it('shows category colour on each card', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('#f97316')).toBeDefined());
  });

  it('renders icon badge with correct background colour', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => {
      const badge = document.querySelector('.cat-mgmt-icon-badge') as HTMLElement;
      expect(badge).toBeDefined();
      // CAT-07: dynamic colour now flows through the --cat-bg custom property
      // instead of an inline `background` style.
      expect(badge?.style.getPropertyValue('--cat-bg')).toBe('#f97316');
    });
  });

  it('uses a contrast-safe foreground on the icon badge (CAT-07)', async () => {
    // Light amber badge -> dark near-black foreground (never fixed white).
    mockListCategories.mockResolvedValue([makeCategory({ colour: '#f59e0b' })]);
    renderScreen();
    await waitFor(() => {
      const badge = document.querySelector('.cat-mgmt-icon-badge') as HTMLElement;
      expect(badge?.style.getPropertyValue('--cat-bg')).toBe('#f59e0b');
      expect(badge?.style.getPropertyValue('--cat-fg')).toBe('#0a0a0a');
    });
  });

  it('uses white foreground for a dark badge colour (CAT-07)', async () => {
    // Dark sky-blue badge -> white foreground.
    mockListCategories.mockResolvedValue([makeCategory({ colour: '#0ea5e9' })]);
    renderScreen();
    await waitFor(() => {
      const badge = document.querySelector('.cat-mgmt-icon-badge') as HTMLElement;
      expect(badge?.style.getPropertyValue('--cat-bg')).toBe('#0ea5e9');
      expect(badge?.style.getPropertyValue('--cat-fg')).toBe('#ffffff');
    });
  });

  it('shows edit and delete buttons on each card', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => {
      const editBtns = document.querySelectorAll('.cat-mgmt-edit-btn');
      const deleteBtns = document.querySelectorAll('.cat-mgmt-delete-btn');
      expect(editBtns.length).toBeGreaterThanOrEqual(1);
      expect(deleteBtns.length).toBeGreaterThanOrEqual(1);
    });
  });

  it('opens delete confirmation modal on delete click', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    const deleteBtn = document.querySelector('.cat-mgmt-delete-btn') as HTMLElement;
    await userEvent.click(deleteBtn);

    await waitFor(() =>
      expect(screen.getByText(/unlink all products/)).toBeDefined(),
    );
  });

  it('calls deleteCategoryScoped on confirm with the session token (CAT-01)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(document.querySelector('.cat-mgmt-delete-btn')!);
    await waitFor(() => expect(screen.getByText('Delete Category')).toBeDefined());

    // Confirm delete — click the danger Delete button in the SettingsPopup footer.
    const modalDeleteBtn = screen.getByRole('button', { name: 'Delete' });
    await userEvent.click(modalDeleteBtn);

    // CAT-01: the scoped command must receive the session token first.
    await waitFor(() =>
      expect(mockDeleteCategory).toHaveBeenCalledWith(TOKEN, 'cat-bakery'),
    );
  });

  it('reports how many products were unlinked after deletion (CAT-02)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    mockDeleteCategory.mockResolvedValue({ affected_products: 3 });
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(document.querySelector('.cat-mgmt-delete-btn')!);
    await waitFor(() => expect(screen.getByText('Delete Category')).toBeDefined());
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));

    // Fluent wraps the interpolated count in Unicode directional-isolate
    // characters (⁨3⁩), so match on the message shape, not a literal regex.
    await waitFor(() =>
      expect(
        screen.getByText((content) => /^unlinked/i.test(content) && content.includes('3')),
      ).toBeDefined(),
    );
  });

  it('surfaces a delete failure instead of swallowing it (CAT-01)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    mockDeleteCategory.mockRejectedValue(new Error('category has linked tax config'));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(document.querySelector('.cat-mgmt-delete-btn')!);
    await waitFor(() => expect(screen.getByText('Delete Category')).toBeDefined());
    await userEvent.click(screen.getByRole('button', { name: 'Delete' }));

    await waitFor(() =>
      // ERR-05: raw backend text never renders — the localized copy does.
      expect(screen.getByText('Failed to delete category')).toBeDefined(),
    );
    expect(screen.queryByText(/category has linked tax config/i)).toBeNull();
  });

  it('calls createCategoryScoped and updateCategoryScoped with the session token (CAT-01)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    // Create flow
    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'Snacks');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    // CAT-01: token must precede the payload in the scoped call.
    await waitFor(() =>
      expect(mockCreateCategory).toHaveBeenCalledWith(
        TOKEN,
        expect.objectContaining({ name: 'Snacks' }),
      ),
    );

    // Edit flow
    await userEvent.click(document.querySelector('.cat-mgmt-edit-btn')!);
    await waitFor(() => expect(screen.getByText('Edit')).toBeDefined());
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));
    await waitFor(() =>
      expect(mockUpdateCategory).toHaveBeenCalledWith(
        TOKEN,
        expect.objectContaining({ id: 'cat-bakery' }),
      ),
    );
  });

  it('opens add modal when Add Category is clicked', async () => {
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    // Add modal heading — should show "Add Category" via FTL
    // The modal heading is also "Add Category" so it may duplicate
    await waitFor(() => expect(screen.queryByText('Cancel')).toBeDefined());
  });

  it('opens edit modal when edit button is clicked', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(document.querySelector('.cat-mgmt-edit-btn')!);
    await waitFor(() => expect(screen.getByText('Edit')).toBeDefined());
  });

  // ── CAT-03: load errors are distinct from an empty store ──────────────

  it('renders a load error state with Retry instead of the empty state (CAT-03)', async () => {
    mockListCategories.mockRejectedValue(new Error('database locked'));
    renderScreen();

    await waitFor(() =>
      expect(screen.getByText('Failed to load categories')).toBeDefined(),
    );
    // The genuine empty-state copy must NOT be shown.
    expect(screen.queryByText('No categories yet')).toBeNull();
    // ERR-05: the raw backend message is NEVER surfaced as detail.
    expect(screen.queryByText('database locked')).toBeNull();
  });

  it('recovers via Retry after a load failure (CAT-03)', async () => {
    mockListCategories
      .mockRejectedValueOnce(new Error('database locked'))
      .mockResolvedValueOnce([makeCategory()]);
    renderScreen();

    await waitFor(() =>
      expect(screen.getByText('Failed to load categories')).toBeDefined(),
    );

    await userEvent.click(screen.getByRole('button', { name: 'Retry' }));
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());
    expect(screen.queryByText('Failed to load categories')).toBeNull();
  });

  // ── CAT-08: overlapping loads resolve in order ────────────────────────

  it('ignores a stale load that resolves after a newer one (CAT-08)', async () => {
    // Load #1 (mount) hangs; load #2 (post-create refresh) resolves first.
    let resolveFirst: (v: CategoryDto[]) => void = () => {};
    let resolveSecond: (v: CategoryDto[]) => void = () => {};
    mockListCategories
      .mockImplementationOnce(
        () =>
          new Promise<CategoryDto[]>((resolve) => {
            resolveFirst = resolve;
          }),
      )
      .mockImplementationOnce(
        () =>
          new Promise<CategoryDto[]>((resolve) => {
            resolveSecond = resolve;
          }),
      );

    renderScreen();
    // Trigger the second load through the create flow (handleCreate calls
    // `await load()` after createCategoryScoped succeeds).
    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'Fresh');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));

    // Second load resolves FIRST with fresh data.
    resolveSecond([makeCategory({ id: 'cat-fresh', name: 'Fresh' })]);
    await waitFor(() => expect(screen.getByText('Fresh')).toBeDefined());

    // The stale first load resolves later with older data — must be ignored.
    resolveFirst([makeCategory({ id: 'cat-stale', name: 'Stale' })]);
    await waitFor(() => expect(screen.queryByText('Stale')).toBeNull());
    expect(screen.getByText('Fresh')).toBeDefined();
  });

  // ── CAT-09: field-level validation ────────────────────────────────────

  it('explains a disabled Save with a localized error once the name is typed then cleared (CAT-09)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    // The Save/Create button stays disabled while the name is empty; the
    // field-level message appears once the operator has typed and cleared it.
    const createBtn = screen.getByRole('button', {
      name: 'Create',
    }) as HTMLButtonElement;
    expect(createBtn.disabled).toBe(true);

    const nameInput = screen.getByPlaceholderText(/e\.g\. bakery/i);
    await userEvent.type(nameInput, 'Snacks');
    await userEvent.clear(nameInput);
    await waitFor(() =>
      expect(screen.getByText('Category name is required')).toBeDefined(),
    );
    expect(mockCreateCategory).not.toHaveBeenCalled();
  });

  it('creates a category once for a double click while the first is in flight', async () => {
    // The id is derived from the name (`colourToId`), so both taps send the SAME id and the
    // SAME name -- refused both by the PRIMARY KEY and by the UNIQUE on `categories.name`.
    // The catch reports `categories-error-create`, so the operator is told the category could
    // not be created while the first tap's category is already behind the modal.
    mockListCategories.mockResolvedValue([]);
    let releaseCreate: ((v: unknown) => void) | undefined;
    mockCreateCategory.mockImplementation(
      () => new Promise((resolve) => { releaseCreate = resolve; }),
    );
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'Snacks');

    const createBtn = screen.getByRole('button', { name: 'Create' });
    // fireEvent, not userEvent.click: userEvent awaits its own act(), which flushes the
    // pending promise chain so the first create would have settled and the clicks would
    // never overlap. The disabled flag React set is dropped for the second click so the
    // guard is what is measured, not the DOM.
    await act(async () => {
      fireEvent.click(createBtn);
      createBtn.removeAttribute('disabled');
      fireEvent.click(createBtn);
    });

    expect(
      mockCreateCategory.mock.calls.length,
      'a double click on Create sent the category create twice; the id and name both ' +
        'collide, and the failure is reported as "could not create"',
    ).toBe(1);

    releaseCreate?.(undefined);
    await waitFor(() => expect(mockCreateCategory).toHaveBeenCalledTimes(1));
  });

  it('rejects a duplicate category ID with a localized conflict error (CAT-09)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]); // id: cat-bakery
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    // "Bakery" derives the same id (cat-bakery) as the existing category.
    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'Bakery');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() =>
      expect(screen.getByText('A category with this ID already exists')).toBeDefined(),
    );
    expect(mockCreateCategory).not.toHaveBeenCalled();
  });

  it('rejects a case-variant name that collides with an existing ID (CAT-04)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]); // id: cat-bakery
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    // "BAKERY" normalises to the same slug (cat-bakery) as the existing card.
    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'BAKERY');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() =>
      expect(screen.getByText('A category with this ID already exists')).toBeDefined(),
    );
    expect(mockCreateCategory).not.toHaveBeenCalled();
  });

  it('rejects a punctuation-variant name that collides with an existing ID (CAT-04)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]); // id: cat-bakery
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    // "Bakery!" slugs to cat-bakery, colliding with the existing category.
    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'Bakery!');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() =>
      expect(screen.getByText('A category with this ID already exists')).toBeDefined(),
    );
    expect(mockCreateCategory).not.toHaveBeenCalled();
  });

  it('derives a stable non-empty ID for a non-ASCII name (CAT-04)', async () => {
    mockListCategories.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    // A fully non-ASCII name must not collapse to the degenerate `cat-` slug.
    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'カフェ');
    const idPreview = document.querySelector('.cat-mgmt-hint code') as HTMLElement;
    expect(idPreview).toBeDefined();
    const derivedId = idPreview?.textContent ?? '';
    expect(derivedId.startsWith('cat-')).toBe(true);
    expect(derivedId.length).toBeGreaterThan(4);
  });

  it('allows a fresh non-conflicting name to create a category (CAT-04)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]); // id: cat-bakery
    mockCreateCategory.mockResolvedValue({ id: 'cat-drinks' });
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'Drinks');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    await waitFor(() =>
      expect(mockCreateCategory).toHaveBeenCalledWith(TOKEN, {
        id: 'cat-drinks',
        name: 'Drinks',
        colour: expect.any(String),
        icon: expect.any(String),
      }),
    );
  });

  it('surfaces a create rejection with a localized error in the modal (CAT-10)', async () => {
    mockListCategories.mockResolvedValue([]);
    mockCreateCategory.mockRejectedValue(new Error('backend exploded'));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    await userEvent.type(screen.getByPlaceholderText(/e\.g\. bakery/i), 'Drinks');
    await userEvent.click(screen.getByRole('button', { name: 'Create' }));
    // CAT-09: raw IPC text must not leak — the modal shows the localized generic.
    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to create category'),
    );
    expect(screen.queryByText(/backend exploded/i)).toBeNull();
    // The modal stays open so the operator can retry.
    expect(screen.getByText('Cancel')).toBeDefined();
  });

  it('surfaces an update rejection with a localized error in the edit modal (CAT-10)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    mockUpdateCategory.mockRejectedValue(new Error('fk violation'));
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(document.querySelector('.cat-mgmt-edit-btn')!);
    await waitFor(() => expect(screen.getByText('Edit')).toBeDefined());
    // The edit input is labelled by the visible "Name" label (htmlFor=cat-edit-name).
    await userEvent.type(screen.getByLabelText('Name'), 'Bakery 2');
    await userEvent.click(screen.getByRole('button', { name: 'Save' }));

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('Failed to update category'),
    );
    expect(screen.queryByText(/fk violation/i)).toBeNull();
  });

  // ── A stored colour outside the palette blocks the edit, and says why ──
  //
  // `editColour` is seeded from the category on screen (:237), and Save is gated
  // only on the NAME (`saveDisabled={!editName.trim()}`, :615). So a category whose
  // colour predates the current palette (an import, or an older build) opens with a
  // value COLOURS does not contain, Save stays ENABLED, and handleEdit refuses at
  // :251-253 with the colour message. That arm is reachable for exactly those rows —
  // every other fixture in this file uses a palette colour, which is why it was dark.
  //
  // The refusal is correct: nothing is written, and the operator is told which field
  // to fix rather than watching Save do nothing.
  it('refuses to save a category whose stored colour left the palette (CAT-09)', async () => {
    mockListCategories.mockResolvedValue([makeCategory({ colour: '#123456' })]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    await userEvent.click(document.querySelector('.cat-mgmt-edit-btn')!);
    await waitFor(() => expect(screen.getByText('Edit')).toBeDefined());

    const save = screen.getByRole('button', { name: 'Save' });
    expect(save, 'the name is populated, so the only gate left is the colour').not.toBeDisabled();
    await userEvent.click(save);

    await waitFor(() =>
      expect(screen.getByRole('alert')).toHaveTextContent('Choose a colour from the palette'),
    );
    expect(mockUpdateCategory, 'a refused field must not reach the write').not.toHaveBeenCalled();
  });

  it('closes the create modal with Escape and leaves it dismissed (CAT-10)', async () => {
    mockListCategories.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());

    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(screen.queryByText('Cancel')).toBeNull());
    // The screen itself stays rendered behind the modal.
    expect(screen.getByText('Add Category')).toBeDefined();
  });

  it('localizes the delete button aria-label via the Fluent bundle (CAT-10)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Bakery')).toBeDefined());

    // category-delete-aria = Delete category { $name } (settings.ftl). Fluent
    // wraps interpolated vars in Unicode bidi isolation marks, so strip them.
    const deleteBtn = document.querySelector('.cat-mgmt-delete-btn');
    const label = (deleteBtn?.getAttribute('aria-label') ?? '').replace(/[\u2066-\u2069]/g, '');
    expect(label).toBe('Delete category Bakery');
  });

  it('navigates the icon radiogroup with arrow keys and a roving tabindex', async () => {
    mockListCategories.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());
    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await waitFor(() => expect(screen.getByText('Cancel')).toBeDefined());

    const group = screen.getByRole('radiogroup', { name: /pick an icon/i });
    const radios = within(group).getAllByRole('radio');
    expect(radios).toHaveLength(7);

    // The default icon is randomized, so locate the checked one — it is the
    // single tab stop (roving tabindex), all others are -1.
    const selectedIdx = radios.findIndex((r) => r.getAttribute('aria-checked') === 'true');
    expect(selectedIdx).toBeGreaterThanOrEqual(0);
    radios.forEach((r, i) => {
      expect(r).toHaveAttribute('tabindex', i === selectedIdx ? '0' : '-1');
    });

    // ArrowRight moves focus + selection to the next icon (wrapping).
    radios[selectedIdx]!.focus();
    await userEvent.keyboard('{ArrowRight}');
    const nextIdx = (selectedIdx + 1) % radios.length;
    expect(radios[nextIdx]!).toHaveAttribute('aria-checked', 'true');
    expect(radios[nextIdx]!).toHaveFocus();

    // ArrowLeft wraps back to the original selection.
    await userEvent.keyboard('{ArrowLeft}');
    expect(radios[selectedIdx]!).toHaveAttribute('aria-checked', 'true');
    expect(radios[selectedIdx]!).toHaveFocus();
  });

  // ── Round 49: the dialog dismissals and the picker seams ─────────
  //
  // Measured before this block: 178/213 statements, 35/45 functions. The
  // uncovered mass was not "more screens" — it was the four seams no case had
  // ever pulled: the edit dialog's close control (closeEdit), the delete
  // dialog's Escape and Cancel (closeDelete), the CLICK paths through the
  // icon/colour pickers (the only one exercised was the keyboard path), and a
  // stale FAILING read (the existing stale case covers the stale success arm
  // at :149; the catch guard at :155 had never run).
  //
  // Ceiling, measured — 205/213 statements after this block, and the eight left
  // are guards the UI cannot reach:
  //   :184, :190  validateCreate's blank-name / invalid-colour arms. The Save
  //               button is disabled while the name trims to empty, and the
  //               colour can only come from COLOURS (the picker's own source).
  //   :244        handleEdit's !editTarget guard: the edit popup unmounts when
  //               the target is null, so its Save cannot dispatch.
  //   :248, :249  handleEdit's blank-name arm — same disabled-Save reason.
  //   :252, :253  handleEdit's invalid-colour arm — same picker-only reason.
  //   :275        confirmDelete's !deleteTarget guard: the footer Delete button
  //               lives inside the dialog that is unmounted the moment the
  //               target clears.

  it('closes the edit dialog from its own close control (closeEdit)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(document.querySelector('.cat-mgmt-edit-btn')).not.toBeNull());

    await userEvent.click(document.querySelector('.cat-mgmt-edit-btn')!);
    const dialog = await screen.findByRole('dialog', { name: 'Edit' });
    await userEvent.click(within(dialog).getByTestId('settings-popup-close'));

    await waitFor(() => expect(screen.queryByRole('dialog', { name: 'Edit' })).toBeNull());
    // Closing is not saving: the category is untouched and no write fired.
    expect(mockUpdateCategory).not.toHaveBeenCalled();
  });

  it('closes the delete confirmation with Escape and again with Cancel (closeDelete)', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(document.querySelector('.cat-mgmt-delete-btn')).not.toBeNull());

    // Escape is the focus trap's own onClose hand-off.
    await userEvent.click(document.querySelector('.cat-mgmt-delete-btn')!);
    await waitFor(() => expect(document.querySelector('.cat-mgmt-delete-warning')).not.toBeNull());
    await userEvent.keyboard('{Escape}');
    await waitFor(() => expect(document.querySelector('.cat-mgmt-delete-warning')).toBeNull());

    // Cancel is the footer's ghost button — a different handler, same outcome.
    await userEvent.click(document.querySelector('.cat-mgmt-delete-btn')!);
    await waitFor(() => expect(document.querySelector('.cat-mgmt-delete-warning')).not.toBeNull());
    const dialog = document
      .querySelector('.cat-mgmt-delete-warning')!
      .closest('[role="dialog"]') as HTMLElement;
    await userEvent.click(within(dialog).getByText('Cancel'));

    await waitFor(() => expect(document.querySelector('.cat-mgmt-delete-warning')).toBeNull());
    expect(mockDeleteCategory).not.toHaveBeenCalled();
  });

  it('selects an icon and a colour by click in the create dialog', async () => {
    mockListCategories.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());
    await userEvent.click(screen.getByText('Add Category').closest('button')!);

    const iconGroup = await screen.findByRole('radiogroup', { name: 'Pick an icon' });
    const icons = within(iconGroup).getAllByRole('radio');
    const unselectedIcon = icons.find((r) => r.getAttribute('aria-checked') === 'false')!;
    await userEvent.click(unselectedIcon);
    expect(unselectedIcon).toHaveAttribute('aria-checked', 'true');
    // Exactly one radio stays checked — a click moves the selection.
    expect(icons.filter((r) => r.getAttribute('aria-checked') === 'true')).toHaveLength(1);

    const colourGroup = screen.getByRole('radiogroup', { name: 'Pick a colour' });
    const swatches = within(colourGroup).getAllByRole('radio');
    const unselectedSwatch = swatches.find((s) => s.getAttribute('aria-checked') === 'false')!;
    await userEvent.click(unselectedSwatch);
    expect(unselectedSwatch).toHaveAttribute('aria-checked', 'true');
    expect(swatches.filter((s) => s.getAttribute('aria-checked') === 'true')).toHaveLength(1);
  });

  it('ignores a non-arrow key in the create icon picker', async () => {
    mockListCategories.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());
    await userEvent.click(screen.getByText('Add Category').closest('button')!);

    const group = await screen.findByRole('radiogroup', { name: 'Pick an icon' });
    const icons = within(group).getAllByRole('radio');
    const checked = icons.find((r) => r.getAttribute('aria-checked') === 'true')!;
    checked.focus();

    // nextRadioValue returns null for anything but an arrow: no selection
    // change, no preventDefault (Tab must still reach the focus trap).
    expect(fireEvent.keyDown(checked, { key: 'a' })).toBe(true);
    expect(checked).toHaveAttribute('aria-checked', 'true');
    expect(icons.filter((r) => r.getAttribute('aria-checked') === 'true')).toHaveLength(1);
  });

  it('walks the create colour radiogroup with arrow keys and a roving tabindex', async () => {
    mockListCategories.mockResolvedValue([]);
    renderScreen();
    await waitFor(() => expect(screen.getByText('Add Category')).toBeDefined());
    await userEvent.click(screen.getByText('Add Category').closest('button')!);

    const group = await screen.findByRole('radiogroup', { name: 'Pick a colour' });
    const swatches = within(group).getAllByRole('radio');
    const selected = swatches.findIndex((s) => s.getAttribute('aria-checked') === 'true');
    expect(selected).toBeGreaterThanOrEqual(0);
    const current = swatches[selected]!;
    current.focus();

    // fireEvent returns !defaultPrevented, so false proves the handler called
    // preventDefault before moving the selection (:329).
    expect(fireEvent.keyDown(current, { key: 'ArrowRight' })).toBe(false);
    const next = (selected + 1) % swatches.length;
    expect(swatches[next]!).toHaveAttribute('aria-checked', 'true');
    expect(swatches[next]!).toHaveFocus();

    fireEvent.keyDown(swatches[next]!, { key: 'ArrowUp' });
    expect(swatches[selected]!).toHaveAttribute('aria-checked', 'true');
    expect(swatches[selected]!).toHaveFocus();

    // A non-arrow key is refused silently — no preventDefault, no move (:328).
    expect(fireEvent.keyDown(swatches[selected]!, { key: 'a' })).toBe(true);
    expect(swatches[selected]!).toHaveAttribute('aria-checked', 'true');
  });

  it('changes the icon and the colour from the edit dialog', async () => {
    mockListCategories.mockResolvedValue([makeCategory()]);
    renderScreen();
    await waitFor(() => expect(document.querySelector('.cat-mgmt-edit-btn')).not.toBeNull());
    await userEvent.click(document.querySelector('.cat-mgmt-edit-btn')!);

    const dialog = await screen.findByRole('dialog', { name: 'Edit' });
    const iconGroup = within(dialog).getByRole('radiogroup', { name: 'Pick an icon' });
    const icons = within(iconGroup).getAllByRole('radio');
    const unselectedIcon = icons.find((r) => r.getAttribute('aria-checked') === 'false')!;
    await userEvent.click(unselectedIcon);
    expect(unselectedIcon).toHaveAttribute('aria-checked', 'true');

    // The edit dialog wires its OWN arrow handlers (:318-:324), separate from
    // the create ones; ArrowDown is the second spelling of "next".
    unselectedIcon.focus();
    fireEvent.keyDown(unselectedIcon, { key: 'ArrowDown' });
    const iconIdx = icons.indexOf(unselectedIcon);
    const nextIcon = icons[(iconIdx + 1) % icons.length]!;
    expect(nextIcon).toHaveAttribute('aria-checked', 'true');

    // 'a' is not an arrow: the edit picker refuses it (:320).
    expect(fireEvent.keyDown(nextIcon, { key: 'a' })).toBe(true);
    expect(nextIcon).toHaveAttribute('aria-checked', 'true');

    const colourGroup = within(dialog).getByRole('radiogroup', { name: 'Pick a colour' });
    const swatches = within(colourGroup).getAllByRole('radio');
    const unselectedSwatch = swatches.find((s) => s.getAttribute('aria-checked') === 'false')!;
    await userEvent.click(unselectedSwatch);
    expect(unselectedSwatch).toHaveAttribute('aria-checked', 'true');

    unselectedSwatch.focus();
    fireEvent.keyDown(unselectedSwatch, { key: 'ArrowLeft' });
    const colourIdx = swatches.indexOf(unselectedSwatch);
    const prevSwatch = swatches[(colourIdx - 1 + swatches.length) % swatches.length]!;
    expect(prevSwatch).toHaveAttribute('aria-checked', 'true');

    // And the edit colour picker refuses it too (:336).
    expect(fireEvent.keyDown(prevSwatch, { key: 'a' })).toBe(true);
    expect(prevSwatch).toHaveAttribute('aria-checked', 'true');

    await userEvent.click(within(dialog).getByTestId('settings-popup-save'));
    await waitFor(() => expect(mockUpdateCategory).toHaveBeenCalled());
    const [, payload] = mockUpdateCategory.mock.calls[0]! as [
      string,
      { id: string; icon: string; colour: string },
    ];
    expect(payload.id).toBe('cat-bakery');
    expect(typeof payload.icon).toBe('string');
    expect(typeof payload.colour).toBe('string');
  });

  it('swallows a stale read that fails after a newer one has answered', async () => {
    // The existing CAT-08 case covers a stale SUCCESS (:149 returns). The CATCH
    // guard at :155 — a read that both loses the race AND fails — had never run,
    // so a failure from an abandoned read had no test proving it is discarded
    // instead of painting an error banner over a list that is already correct.
    //
    // Two independent writers are needed to produce two overlapping reads: the
    // DELETE holds 'deleting' and the CREATE holds 'saving', so a second write
    // from the same dialog is disabled until the first follow-up read lands.
    mockListCategories.mockResolvedValue([makeCategory()]);
    const box: {
      release: ((v: CategoryDto[]) => void) | null;
      fail: ((e: Error) => void) | null;
    } = { release: null, fail: null };
    renderScreen();
    await waitFor(() => expect(document.querySelector('.cat-mgmt-delete-btn')).not.toBeNull());

    // Queue the hang only NOW: the mount read already consumed the default, so
    // the next call is the delete's follow-up read.
    mockListCategories.mockImplementationOnce(
      () => new Promise<CategoryDto[]>((res, rej) => {
        box.release = res;
        box.fail = rej;
      }),
    );

    // First writer: delete. Its follow-up read is the one left hanging.
    await userEvent.click(document.querySelector('.cat-mgmt-delete-btn')!);
    await waitFor(() => expect(document.querySelector('.cat-mgmt-delete-warning')).not.toBeNull());
    const deleteDialog = document
      .querySelector('.cat-mgmt-delete-warning')!
      .closest('[role="dialog"]') as HTMLElement;
    await userEvent.click(within(deleteDialog).getByText('Delete'));
    await waitFor(() => expect(mockDeleteCategory).toHaveBeenCalled());
    expect(box.fail).not.toBeNull();

    // Second writer: create. Its follow-up read answers at once and wins.
    mockListCategories.mockResolvedValueOnce([makeCategory({ id: 'cat-pastry', name: 'Pastry' })]);
    await userEvent.click(screen.getByText('Add Category').closest('button')!);
    await userEvent.type(document.querySelector('#cat-new-name') as HTMLInputElement, 'Pastry');
    await userEvent.click(screen.getByTestId('settings-popup-save'));
    await waitFor(() => expect(screen.getByText('Pastry')).toBeDefined());

    // The abandoned read now fails. Nothing may change: the list keeps the newer
    // answer and no error banner may appear above it.
    await act(async () => {
      box.fail!(new Error('late failure'));
      await new Promise((r) => setTimeout(r, 0));
    });

    expect(screen.getByText('Pastry')).toBeDefined();
    expect(screen.queryByText(/Failed to load categories/)).toBeNull();
  });
});
