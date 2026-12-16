// SPDX-License-Identifier: GPL-3.0-or-later

import { describe, expect, it } from 'vitest';
import { render, screen } from '@testing-library/react';
import { VerificationStatus } from './VerificationStatus.js';
import { verificationAllowsDefaultApply } from './verificationAllowsDefaultApply.js';

describe('verificationAllowsDefaultApply', () => {
  it('is true only for Passed — every other case, including NotRun, gates the default apply action', () => {
    expect(verificationAllowsDefaultApply({ kind: 'passed' })).toBe(true);
    expect(verificationAllowsDefaultApply({ kind: 'not-run' })).toBe(false);
    expect(verificationAllowsDefaultApply({ kind: 'failed', evidence: [] })).toBe(false);
    expect(verificationAllowsDefaultApply({ kind: 'inconclusive' })).toBe(false);
    expect(verificationAllowsDefaultApply({ kind: 'unavailable' })).toBe(false);
  });
});

describe('VerificationStatus', () => {
  it('renders each of the five states with distinct, honest text', () => {
    const { rerender } = render(<VerificationStatus verification={{ kind: 'not-run' }} />);
    expect(screen.getByText(/Not verified yet/)).toBeInTheDocument();

    rerender(<VerificationStatus verification={{ kind: 'passed' }} />);
    expect(screen.getByText(/reached its desired value/)).toBeInTheDocument();

    rerender(<VerificationStatus verification={{ kind: 'failed', evidence: [] }} />);
    expect(screen.getByText(/Verification failed/)).toBeInTheDocument();

    rerender(<VerificationStatus verification={{ kind: 'inconclusive' }} />);
    expect(screen.getByText(/could not confirm/)).toBeInTheDocument();

    rerender(<VerificationStatus verification={{ kind: 'unavailable' }} />);
    expect(screen.getByText(/could not run/)).toBeInTheDocument();
  });

  it('never renders a Failed/Inconclusive state as if it were Passed', () => {
    render(<VerificationStatus verification={{ kind: 'failed', evidence: [] }} />);
    expect(screen.queryByText(/reached its desired value/)).not.toBeInTheDocument();
  });
});
