// SPDX-License-Identifier: GPL-3.0-or-later

import {
  Tabs as AriaTabs,
  type TabsProps as AriaTabsProps,
  TabList,
  Tab,
  TabPanel,
  type Key,
} from 'react-aria-components';
import './Tabs.css';

export interface TabItem {
  id: string;
  label: string;
  content: React.ReactNode;
}

export interface TabsProps extends Omit<AriaTabsProps, 'children'> {
  items: readonly TabItem[];
  'aria-label': string;
}

export function Tabs({ items, className, ...props }: TabsProps): React.JSX.Element {
  return (
    <AriaTabs {...props} className={['lf-tabs', className].filter(Boolean).join(' ')}>
      <TabList className="lf-tabs__list" items={items}>
        {(item: TabItem) => (
          <Tab id={item.id} className="lf-tabs__tab">
            {item.label}
          </Tab>
        )}
      </TabList>
      {items.map((item) => (
        <TabPanel key={item.id} id={item.id} className="lf-tabs__panel">
          {item.content}
        </TabPanel>
      ))}
    </AriaTabs>
  );
}

export type { Key as TabKey };
