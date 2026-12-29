import { describe, expect, it } from 'vitest';
import { buildOptionsJson } from './options';

// The weighting and the filter of the dependency edges reach `options_json`
// under their keys, and only when given (docs/design/dep-routing.md, 3.7, 3.8).
describe('depEmphasis and depFilter', () => {
  it('are left out when not given', () => {
    expect(buildOptionsJson({ depEmphasis: null, depFilter: undefined })).toBeUndefined();
  });

  it('are written under their keys', () => {
    expect(
      JSON.parse(buildOptionsJson({ depEmphasis: 'tiered', depFilter: 'delayed' })!),
    ).toEqual({ dep_emphasis: 'tiered', dep_filter: 'delayed' });
    expect(
      JSON.parse(buildOptionsJson({ depFilter: 'selected', highlightTaskId: 't2' })!),
    ).toEqual({ dep_filter: 'selected', highlight_task_id: 't2' });
  });
});
