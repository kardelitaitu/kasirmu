/**
 * TopologyToolRack — the one interactive surface the editor's suites never
 * type into.
 *
 * Every editor suite opens a rack panel and asserts a tool card is THERE; the
 * Share panel's template-save popover was only ever rendered, never driven. Its
 * four handlers (input change, Enter, Escape, Save) each carry their own
 * statement, so a regression in any of them — Enter saving the PREVIOUS name,
 * Escape leaving the draft behind — would have shipped green.
 */
import { describe, it, expect, vi } from 'vitest';
import { fireEvent, render, screen, within } from '@testing-library/react';
import { withFluent } from '@/i18n/test-utils';
import { TopologyToolRack } from '@/features/locations/topologyToolRack';
import type { TopologyToolRackProps } from '@/features/locations/topologyToolRack';
import multiLocationFtl from '@/locales/multi-location.ftl?raw';

type Props = TopologyToolRackProps;

/**
 * The rack takes its localizer as a PROP, so this suite hands it a stub that
 * answers with the message ID. The component's own copy still renders through
 * <Localized> (which resolves against the real bundle below), so the strings
 * asserted in the DOM are the shipped ones; only the prop-driven placeholder
 * and aria strings read back as IDs.
 */
function makeL10n(): Props['l10n'] {
  return { getString: (id: string) => id, bundles: [] } as unknown as Props['l10n'];
}

function makeProps(over: Partial<Props> = {}): Props {
  return {
    l10n: makeL10n(),
    rackPanel: 'share',
    onTogglePanel: vi.fn(),
    onClosePanel: vi.fn(),
    hasSelection: false,
    canDelete: false,
    canUndo: false,
    canRedo: false,
    onDeleteSelected: vi.fn(),
    onUndo: vi.fn(),
    onRedo: vi.fn(),
    allowLegacyApply: false,
    onAddNode: vi.fn(),
    warehouseTierAllowed: true,
    onAutoLayout: vi.fn(),
    wireRouting: 'curved',
    onToggleWireRouting: vi.fn(),
    anyBentWires: false,
    snapEnabled: true,
    onToggleSnap: vi.fn(),
    panToolActive: false,
    onTogglePanTool: vi.fn(),
    wireLabelsVisible: true,
    onToggleWireLabels: vi.fn(),
    onExport: vi.fn(),
    onImport: vi.fn(),
    templateSaveOpen: false,
    onToggleTemplateSave: vi.fn(),
    templateName: '',
    onTemplateNameChange: vi.fn(),
    onSaveTemplate: vi.fn(),
    onOpenTemplates: vi.fn(),
    templatesOpen: false,
    savedTemplates: [],
    onLoadTemplate: vi.fn(),
    onDeleteTemplate: vi.fn(),
    ...over,
  };
}

function renderRack(over: Partial<Props> = {}) {
  const props = makeProps(over);
  const view = render(withFluent(<TopologyToolRack {...props} />, multiLocationFtl));
  return { props, view };
}

describe('TopologyToolRack — the template-save popover', () => {
  it('forwards typed text, saves on Enter, and clears on Escape', () => {
    const { props } = renderRack({ templateSaveOpen: true, templateName: 'Front of house' });
    const input = screen.getByPlaceholderText('topology-template-name-placeholder') as HTMLInputElement;
    expect(input.value).toBe('Front of house');
    fireEvent.change(input, { target: { value: 'Front of hous' } });
    expect(props.onTemplateNameChange).toHaveBeenCalledWith('Front of hous');
    // A key that is neither Enter nor Escape must do nothing at all.
    fireEvent.keyDown(input, { key: 'a' });
    expect(props.onSaveTemplate).not.toHaveBeenCalled();
    expect(props.onToggleTemplateSave).not.toHaveBeenCalled();
    fireEvent.keyDown(input, { key: 'Enter' });
    expect(props.onSaveTemplate).toHaveBeenCalledWith('Front of house');
    fireEvent.keyDown(input, { key: 'Escape' });
    expect(props.onToggleTemplateSave).toHaveBeenCalledTimes(1);
    expect(props.onTemplateNameChange).toHaveBeenLastCalledWith('');
  });

  it('saves the current draft from the popover button', () => {
    const { props, view } = renderRack({ templateSaveOpen: true, templateName: 'Bar layout' });
    fireEvent.click(view.container.querySelector('.rack-template-save') as HTMLElement);
    expect(props.onSaveTemplate).toHaveBeenCalledWith('Bar layout');
  });

  it('lists saved templates with load and delete per row, and says so when empty', () => {
    const { props, view } = renderRack({ templatesOpen: true, savedTemplates: ['Bar layout', 'Patio'] });
    const rows = view.container.querySelectorAll('.rack-template-item');
    expect(rows).toHaveLength(2);
    fireEvent.click(within(rows[1] as HTMLElement).getByText('Load'));
    expect(props.onLoadTemplate).toHaveBeenCalledWith('Patio');
    fireEvent.click(within(rows[0] as HTMLElement).getByText('Delete'));
    expect(props.onDeleteTemplate).toHaveBeenCalledWith('Bar layout');

    renderRack({ templatesOpen: true, savedTemplates: [] });
    expect(screen.getByText('No saved templates')).toBeTruthy();
  });

  it('opens the view panel tools and reports the pan tool as pressed', () => {
    const { props, view } = renderRack({ rackPanel: 'view', panToolActive: true });
    const pan = screen.getByText('Pan tool').closest('button') as HTMLButtonElement;
    expect(pan.getAttribute('aria-pressed')).toBe('true');
    fireEvent.click(pan);
    expect(props.onTogglePanTool).toHaveBeenCalledTimes(1);
    // The panel header's close control belongs to the RACK, not to the page.
    fireEvent.click(view.container.querySelector('.rack-panel-close') as HTMLElement);
    expect(props.onClosePanel).toHaveBeenCalledTimes(1);
  });
});
