/**
 * Weather widget settings: unit toggle (F/C) and the resolved location label.
 */

import { useEffect, useState } from 'react';
import { Panel } from './Panel';
import { Segmented } from './Segmented';
import { loadConfig, saveConfig } from '../lib/widget-config';
import { WEATHER_CONFIG_ID, type WeatherConfig } from '../lib/widgets/weather';

export function WidgetSettings() {
  const [weatherUnit, setWeatherUnit] = useState<'F' | 'C'>('F');
  const [weatherLabel, setWeatherLabel] = useState<string>('');

  useEffect(() => {
    const w = loadConfig<WeatherConfig>(WEATHER_CONFIG_ID);
    if (w?.unit) setWeatherUnit(w.unit);
    if (w?.label) setWeatherLabel(w.label);
  }, []);

  const saveWeather = (next: Partial<WeatherConfig>) => {
    const current = loadConfig<WeatherConfig>(WEATHER_CONFIG_ID) ?? {};
    saveConfig<WeatherConfig>(WEATHER_CONFIG_ID, { ...current, ...next });
  };

  return (
    <Panel>
      <h2 className="font-medium">Weather</h2>
      <p className="text-sm text-text-secondary mt-1">
        From Open-Meteo. The first time, your browser asks for your location
        {weatherLabel ? ` (now: ${weatherLabel})` : ''}.
      </p>
      <div className="mt-3">
        <Segmented
          label="Unit"
          value={weatherUnit}
          options={[
            { value: 'C', label: '°C' },
            { value: 'F', label: '°F' },
          ]}
          onChange={(u) => {
            setWeatherUnit(u);
            saveWeather({ unit: u });
          }}
        />
      </div>
    </Panel>
  );
}
