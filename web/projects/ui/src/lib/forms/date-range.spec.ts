/**
 * Tests of the linked ends of a date range: with Material's range input,
 * a start typed after the end shown becomes valid again once the end is
 * typed after it, and the other way round.
 */
import { ApplicationRef, Component } from '@angular/core';
import { TestBed } from '@angular/core/testing';
import { FormControl, FormGroup, ReactiveFormsModule } from '@angular/forms';
import { provideNativeDateAdapter } from '@angular/material/core';
import { MatDatepickerModule } from '@angular/material/datepicker';
import { MatFormFieldModule } from '@angular/material/form-field';

import { linkDateRange } from './date-range';

@Component({
  imports: [MatDatepickerModule, MatFormFieldModule, ReactiveFormsModule],
  providers: [provideNativeDateAdapter()],
  template: `
    <mat-form-field [formGroup]="form">
      <mat-label>Period</mat-label>
      <mat-date-range-input [rangePicker]="picker">
        <input matStartDate formControlName="start" aria-label="Start" />
        <input matEndDate formControlName="end" aria-label="End" />
      </mat-date-range-input>
      <mat-date-range-picker #picker />
    </mat-form-field>
  `,
})
class Host {
  readonly form = new FormGroup({
    start: new FormControl<Date | null>(new Date(2026, 11, 7)),
    end: new FormControl<Date | null>(new Date(2026, 11, 13)),
  });
  linked = false;

  link(): void {
    linkDateRange(this.form.controls.start, this.form.controls.end);
  }
}

describe('linkDateRange', () => {
  async function render(link: boolean) {
    TestBed.configureTestingModule({});
    const fixture = TestBed.createComponent(Host);
    if (link) fixture.componentInstance.link();
    fixture.detectChanges();
    await fixture.whenStable();
    const host = fixture.nativeElement as HTMLElement;
    const type = async (label: string, value: string) => {
      const input = host.querySelector<HTMLInputElement>(`input[aria-label="${label}"]`)!;
      input.value = value;
      input.dispatchEvent(new Event('input'));
      await TestBed.inject(ApplicationRef).whenStable();
    };
    return { form: fixture.componentInstance.form, type };
  }

  it('lets a start typed after the end shown become valid once the end follows', async () => {
    const { form, type } = await render(true);
    await type('Start', '1/6/2027');
    expect(form.controls.start.valid).toBe(false);
    await type('End', '1/8/2027');
    expect([form.controls.start.valid, form.controls.end.valid]).toEqual([true, true]);
  });

  it('lets an end typed before the start shown become valid once the start precedes it', async () => {
    const { form, type } = await render(true);
    await type('End', '11/2/2026');
    expect(form.controls.end.valid).toBe(false);
    await type('Start', '11/1/2026');
    expect([form.controls.start.valid, form.controls.end.valid]).toEqual([true, true]);
  });

  it('is what Material lacks on its own', async () => {
    const { form, type } = await render(false);
    await type('Start', '1/6/2027');
    await type('End', '1/8/2027');
    expect(form.controls.start.valid).toBe(false);
  });
});
