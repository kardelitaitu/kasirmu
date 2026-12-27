import { describe, it, expect, vi } from 'vitest';
import { useState } from 'react';
import { render, screen, fireEvent } from '@testing-library/react';
import type { Dispatch, SetStateAction } from 'react';
import { RoleAssignmentMatrix } from '@/features/staff/components/RoleAssignmentMatrix';
import type { FormData } from '@/features/staff/components/StaffDetailDrawer';
import type { LocationProfile } from '@/api/locations';
import type { WorkspaceTypeDto } from '@/api/workspaces';
import type { LegalEntity } from '@/api/legalEntities';

// The matrix reads and writes the drawer's form, and every toggle is a
// FUNCTIONAL update, so a static prop would make the assertions vacuous. The
// harness owns real state: what the tree re-renders with IS what setForm wrote.
vi.mock('@fluent/react', () => ({
  useLocalization: () => ({ l10n: { getString: (id: string) => id } }),
  // Renders the KEY, so every localized label (legend, dimension titles, hints)
  // and every localized aria-label read as the same token and one assertion
  // style covers both.
  Localized: ({ id }: { id: string; children: React.ReactNode }) => <span>{id}</span>,
}));

function makeForm(overrides: Partial<FormData> = {}): FormData {
  return {
    username: 'john',
    displayName: 'John Doe',
    roleId: 'role-staff',
    scopeMode: 'global',
    branchesAll: true,
    branchIds: [],
    workspacesAll: true,
    workspaceKeys: [],
    resourceScope: 'organization',
    resourceId: '',
    dateOfBirth: '',
    phone: '',
    nationalIdType: 'nik',
    nationalId: '',
    email: '',
    monthlyTakeHome: '',
    emergencyContactName: '',
    emergencyContactPhone: '',
    jobTitle: '',
    notes: '',
    address: '',
    language: 'en',
    avatar: '',
    taxId: '',
    nationalIdExpiresAt: '',
    addressStreet: '',
    addressCity: '',
    addressProvince: '',
    addressPostalCode: '',
    addressCountry: 'MU',
    ...overrides,
  } as FormData;
}

const BRANCHES = [
  { id: 'b-1', name: 'Curepipe' },
  { id: 'b-2', name: 'Port Louis' },
] as unknown as LocationProfile[];

const WORKSPACES = [
  { key: 'w-resto', name: 'Restaurant', description: 'Dine in', icon: 'restaurant' },
  { key: 'w-store', name: 'Store', description: 'Retail counter', icon: 'store' },
  { key: 'w-inv', name: 'Inventory', description: 'Stock room', icon: 'inventory' },
  { key: 'w-admin', name: 'Admin', description: 'Back office', icon: 'admin' },
  { key: 'w-odd', name: 'Reports', description: 'Odd icon', icon: 'unknown-icon' },
] as unknown as WorkspaceTypeDto[];

const ENTITIES = [
  { id: 'e-1', name: 'Kasir MU Ltd' },
  { id: 'e-2', name: 'Kasir MU Holdings' },
] as unknown as LegalEntity[];

interface HarnessProps {
  initial?: Partial<FormData>;
  branches?: LocationProfile[];
  allWorkspaces?: WorkspaceTypeDto[];
  entities?: LegalEntity[];
  disabled?: boolean;
  onForm?: (form: FormData) => void;
}

function Harness({ initial, branches = BRANCHES, allWorkspaces = WORKSPACES, entities = ENTITIES, disabled = false }: HarnessProps) {
  const [form, setForm] = useState<FormData>(makeForm(initial));
  const setFormSpy: Dispatch<SetStateAction<FormData>> = (next) => {
    setForm(next);
  };
  return (
    <RoleAssignmentMatrix
      form={form}
      setForm={setFormSpy}
      branches={branches}
      allWorkspaces={allWorkspaces}
      entities={entities}
      disabled={disabled}
    />
  );
}

const branchCheckboxes = () => screen.getAllByRole('checkbox').filter((el) => el.closest('.staff-mgmt-ws-checkboxes') !== null);

describe('RoleAssignmentMatrix — scope mode', () => {
  it('hides the branch and workspace dimensions in global mode', () => {
    render(<Harness />);
    expect(screen.queryByText('staff-assignment-branches-label')).toBeNull();
    expect(screen.queryByText('staff-assignment-workspaces-label')).toBeNull();
    // The resource axis is orthogonal to the dimensions, so it is always there.
    expect(screen.getByLabelText('staff-assignment-resource-label')).toBeInTheDocument();
  });

  it('reveals both dimensions when the operator restricts the assignment', () => {
    render(<Harness />);
    fireEvent.click(screen.getByLabelText('staff-assignment-scoped'));
    expect(screen.getByText('staff-assignment-branches-label')).toBeInTheDocument();
    expect(screen.getByText('staff-assignment-workspaces-label')).toBeInTheDocument();
    expect(screen.getByLabelText('staff-assignment-all-branches')).toBeChecked();
    expect(screen.getByLabelText('staff-assignment-all-workspaces')).toBeChecked();
  });

  it('pins each radio to its own mode so the pair cannot express both', () => {
    render(<Harness initial={{ scopeMode: 'scoped' }} />);
    expect(screen.getByLabelText('staff-assignment-scoped')).toBeChecked();
    expect(screen.getByLabelText('staff-assignment-global')).not.toBeChecked();
    fireEvent.click(screen.getByLabelText('staff-assignment-global'));
    expect(screen.queryByText('staff-assignment-branches-label')).toBeNull();
  });
});

describe('RoleAssignmentMatrix — branch dimension', () => {
  it('shows the branch list only when the dimension is an explicit list', () => {
    render(<Harness initial={{ scopeMode: 'scoped', branchesAll: true }} />);
    expect(screen.queryByText('Curepipe')).toBeNull();
    fireEvent.click(screen.getByLabelText('staff-assignment-all-branches'));
    expect(screen.getByText('Curepipe')).toBeInTheDocument();
    expect(screen.getByText('Port Louis')).toBeInTheDocument();
  });

  it('adds then removes a branch, and checking all clears the list', () => {
    render(<Harness initial={{ scopeMode: 'scoped', branchesAll: false }} />);
    const [curepipe, portLouis] = branchCheckboxes();
    fireEvent.click(curepipe!);
    expect(curepipe).toBeChecked();
    expect(portLouis).not.toBeChecked();

    fireEvent.click(curepipe!);
    expect(curepipe).not.toBeChecked();

    fireEvent.click(curepipe!);
    fireEvent.click(screen.getByLabelText('staff-assignment-all-branches'));
    expect(branchCheckboxes().length).toBe(0);
  });

  it('renders no branch list when the store has no branch profiles yet', () => {
    render(<Harness initial={{ scopeMode: 'scoped', branchesAll: false }} branches={[]} />);
    expect(branchCheckboxes().length).toBe(0);
  });
});

describe('RoleAssignmentMatrix — workspace dimension', () => {
  it('renders one row per workspace with its description', () => {
    render(<Harness initial={{ scopeMode: 'scoped', workspacesAll: false }} />);
    expect(screen.getByText('Restaurant')).toBeInTheDocument();
    expect(screen.getByText('Dine in')).toBeInTheDocument();
    expect(screen.getAllByText(/Retail counter|Stock room|Back office|Odd icon/)).toHaveLength(4);
  });

  it('draws a distinct icon per workspace kind and falls back for an unknown one', () => {
    render(<Harness initial={{ scopeMode: 'scoped', workspacesAll: false }} />);
    // Five rows carry an icon, and the unknown kind still gets the default glyph
    // rather than an empty box.
    const icons = document.querySelectorAll('.staff-mgmt-ws-icon');
    expect(icons).toHaveLength(5);
    const paths = new Set(Array.from(icons).map((el) => el.querySelector('svg')?.innerHTML));
    expect(paths.size).toBe(5);
  });

  it('adds then removes a workspace key', () => {
    render(<Harness initial={{ scopeMode: 'scoped', workspacesAll: false }} />);
    const [, , inv] = branchCheckboxes();
    fireEvent.click(inv!);
    expect(inv).toBeChecked();
    fireEvent.click(inv!);
    expect(inv).not.toBeChecked();
  });

  it('hides the workspace list while the dimension is all, and clears it on all', () => {
    render(<Harness initial={{ scopeMode: 'scoped', workspacesAll: true }} />);
    expect(screen.queryByText('Restaurant')).toBeNull();
    fireEvent.click(screen.getByLabelText('staff-assignment-all-workspaces'));
    expect(screen.getByText('Restaurant')).toBeInTheDocument();
    const [first] = branchCheckboxes();
    fireEvent.click(first!);
    expect(first).toBeChecked();
    fireEvent.click(screen.getByLabelText('staff-assignment-all-workspaces'));
    expect(screen.queryByText('Restaurant')).toBeNull();
  });
});

describe('RoleAssignmentMatrix — resource axis (ADR #47)', () => {
  it('offers the three axis options', () => {
    render(<Harness />);
    const select = screen.getByLabelText('staff-assignment-resource-label');
    expect(select.tagName).toBe('SELECT');
    expect(Array.from((select as HTMLSelectElement).options).map((o) => o.value)).toEqual([
      'organization',
      'legal_entity',
      'location',
    ]);
  });

  it('asks for a resource once the axis leaves organization', () => {
    render(<Harness initial={{ resourceScope: 'legal_entity' }} />);
    expect(screen.getByText('staff-assignment-resource-required-hint')).toBeInTheDocument();
  });

  it('lists the active legal entities and stores the chosen id', () => {
    render(<Harness initial={{ resourceScope: 'legal_entity', resourceId: '' }} />);
    const select = screen.getByLabelText('staff-assignment-resource-entity-select') as HTMLSelectElement;
    expect(Array.from(select.options).map((o) => o.textContent)).toEqual([
      'staff-assignment-resource-entity-select',
      'Kasir MU Ltd',
      'Kasir MU Holdings',
    ]);
    fireEvent.change(select, { target: { value: 'e-2' } });
    expect((screen.getByLabelText('staff-assignment-resource-entity-select') as HTMLSelectElement).value).toBe('e-2');
    // A chosen resource retires the hint.
    expect(screen.queryByText('staff-assignment-resource-required-hint')).toBeNull();
  });

  it('explains an empty entity roster instead of showing a blank picker', () => {
    render(<Harness initial={{ resourceScope: 'legal_entity' }} entities={[]} />);
    expect(screen.getByText('staff-assignment-resource-empty-hint')).toBeInTheDocument();
    expect(screen.queryByText('staff-assignment-resource-required-hint')).toBeNull();
  });

  it('lists branches as location options and clears the id when the axis changes', () => {
    render(<Harness initial={{ resourceScope: 'location', resourceId: 'b-1' }} />);
    const select = screen.getByLabelText('staff-assignment-resource-location-select') as HTMLSelectElement;
    expect(Array.from(select.options).map((o) => o.textContent)).toEqual([
      'staff-assignment-resource-location-select',
      'Curepipe',
      'Port Louis',
    ]);
    expect(select.value).toBe('b-1');
    fireEvent.change(select, { target: { value: 'b-2' } });
    expect((screen.getByLabelText('staff-assignment-resource-location-select') as HTMLSelectElement).value).toBe('b-2');

    // Switching the axis must not carry a location id onto the entity axis.
    fireEvent.change(screen.getByLabelText('staff-assignment-resource-label'), { target: { value: 'legal_entity' } });
    const entitySelect = screen.getByLabelText('staff-assignment-resource-entity-select') as HTMLSelectElement;
    expect(entitySelect.value).toBe('');
    expect(screen.getByText('staff-assignment-resource-required-hint')).toBeInTheDocument();
  });

  it('explains an empty location roster', () => {
    render(<Harness initial={{ resourceScope: 'location' }} branches={[]} />);
    expect(screen.getByText('staff-assignment-resource-empty-hint')).toBeInTheDocument();
    expect(screen.queryByText('staff-assignment-resource-required-hint')).toBeNull();
  });
});

describe('RoleAssignmentMatrix — the incomplete-profile gate (ADR #35 D6)', () => {
  it('drops the whole section out of the a11y tree at once', () => {
    render(<Harness initial={{ scopeMode: 'scoped', branchesAll: false }} disabled />);
    const fieldset = document.querySelector('fieldset.staff-mgmt-ws-section') as HTMLFieldSetElement;
    expect(fieldset.disabled).toBe(true);
    // The gate is on the fieldset, so every control inside reports disabled even
    // though none of them sets its own attribute.
    // The fieldset's own disabled state is what removes the controls; the
    // .disabled PROPERTY only reflects an attribute on the control itself, so the
    // inherited state is the :disabled pseudo-class.
    for (const control of Array.from(fieldset.querySelectorAll('input, select'))) {
      expect(control.matches(':disabled')).toBe(true);
    }
  });
});
